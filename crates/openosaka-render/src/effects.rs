//! The WGSL effects of mods: a material effect replaces the fragment program of the draws whose material names it, and a
//! screen effect runs over the room picture. An author writes `fn effect(in: Effect) -> vec4<f32>`, and `fn outline` for a
//! line round the material; this module adds the rest (`shaders/effect*.wgsl`), compiles it when the renderer is built
//! and, for a shader the GPU refuses, keeps the game's shading and says why once. The interface between the two is
//! documented in `docs/modding/Shaders.md`. Not in the original.

use std::collections::HashSet;
use std::fmt::Write as _;

use openosaka_config::MILLI;
use openosaka_content::model::MaterialDef;
use openosaka_content::shader::{MAX_MATERIAL_MAPS, has_outline};
use openosaka_scene::scene::{Asset, ModEffect, PreparedDraw};

use crate::{
    constants::{FRAME_BLOCK_BYTES, ROW_BYTES},
    context::block_on,
    draws::takes_mod_lights,
    pipelines::{
        EffectPipelines, EffectProgram, PIPELINES_PER_EFFECT, create_clamp_sampler, effect_pipeline_index,
        scene_pipeline_layout, scene_source, source_sample,
    },
};

const INPUT: &str = include_str!("shaders/effect.wgsl");
const MATERIAL: &str = include_str!("shaders/effect_material.wgsl");
const MATERIAL_SHADOWS: &str = include_str!("shaders/effect_shadows.wgsl");
const MATERIAL_OUTLINE: &str = include_str!("shaders/effect_outline.wgsl");
const SCREEN: &str = include_str!("shaders/effect_screen.wgsl");
/// The bind group of a material's maps, after the draw's, the frame's and the room shadows'.
pub(crate) const MAPS_GROUP: u32 = 3;
/// What the names the game declares in an effect's module start with.
const PREFIX: &str = "oo_";
/// Longest compiler message a warning quotes, in characters.
const MESSAGE_CHARS: usize = 600;
/// The stack a shader compiles on; only reserved, and more than the text `check_shader_source` takes can need.
const COMPILER_STACK: usize = 32 << 20;

/// What the effects are compiled for: the scene pass they draw in.
pub(crate) struct EffectTarget<'a> {
    pub(crate) depth_format: wgpu::TextureFormat,
    pub(crate) samples: u32,
    pub(crate) mip_bias_milli: i32,
    pub(crate) scene_layout: &'a wgpu::BindGroupLayout,
    pub(crate) frame_layout: &'a wgpu::BindGroupLayout,
    pub(crate) shadow_layout: Option<&'a wgpu::BindGroupLayout>,
}

/// The module of a material effect, with the programs of the outline when the author's text has one.
struct MaterialModule {
    module: wgpu::ShaderModule,
    outline: bool,
}

/// What a material is drawn with: indices of its effect and of its set of maps.
#[derive(Clone, Copy)]
struct MaterialEffect {
    effect: usize,
    maps: usize,
}

/// How a draw with a material effect is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EffectDraw {
    /// The place of its pipelines in [`crate::pipelines::PipelineSet::effects`].
    pub(crate) slot: usize,
    /// Its maps, for [`Effects::map_group`].
    pub(crate) maps: usize,
}

/// The textures of one set of maps, by index in the scene's textures; `None` reads zero.
type MapSet = [Option<usize>; MAX_MATERIAL_MAPS];

/// The compiled effects of a scene, by index into [`openosaka_scene::scene::SceneAssets::effects`].
pub(crate) struct Effects {
    /// The material module of each effect a material names; `None` for one that does not compile or is not a material's.
    materials: Vec<Option<MaterialModule>>,
    /// The screen pipeline of each effect a rule names; `None` likewise.
    screens: Vec<Option<wgpu::RenderPipeline>>,
    /// By asset and material: the effect that draws it.
    by_material: Vec<Vec<Option<MaterialEffect>>>,
    /// The different sets of maps of the materials, and the bind group of each once [`Effects::bind_maps`] made them.
    map_sets: Vec<MapSet>,
    map_groups: Vec<wgpu::BindGroup>,
    /// The layouts of the material pipelines and of their maps, when any material module exists.
    material_layout: Option<(wgpu::PipelineLayout, wgpu::BindGroupLayout)>,
    /// The layout of a screen effect's picture (group 0).
    pub(crate) picture_layout: wgpu::BindGroupLayout,
    pub(crate) sampler: wgpu::Sampler,
    depth_format: wgpu::TextureFormat,
    samples: u32,
    shadows: bool,
    /// The messages for the frontend to show, taken by [`crate::GpuContext::take_effect_warnings`].
    pub(crate) warnings: Vec<String>,
}

impl Effects {
    /// Compiles the effects `list`, which the materials of `assets` name by name, for `target`; `enabled` false
    /// (`graphics.mod_shaders`) compiles none. `texture` is the index of the scene's texture of a name.
    pub(crate) fn new(
        device: &wgpu::Device,
        list: &[ModEffect],
        assets: &[Asset],
        texture: &dyn Fn(&str) -> Option<usize>,
        target: &EffectTarget<'_>,
        enabled: bool,
    ) -> Self {
        let picture_layout = picture_layout(device);
        let mut effects = Self {
            materials: Vec::new(),
            screens: Vec::new(),
            by_material: Vec::new(),
            map_sets: Vec::new(),
            map_groups: Vec::new(),
            material_layout: None,
            picture_layout,
            sampler: create_clamp_sampler(device),
            depth_format: target.depth_format,
            samples: target.samples,
            shadows: target.shadow_layout.is_some(),
            warnings: Vec::new(),
        };
        if !enabled || list.is_empty() {
            return effects;
        }
        let engine = prefixed(&scene_source(effects.shadows, target.mip_bias_milli));
        let sample = source_sample(target.mip_bias_milli).replace("source_", "oo_source_");
        for effect in list {
            let module = effect.material.then(|| {
                let source = material_source(&effect.source, &engine, &sample, effects.shadows, target.mip_bias_milli);
                let module = effects.checked(device, effect, "material", || module(device, effect, source))?;
                Some(MaterialModule { module, outline: has_outline(&effect.source) })
            });
            effects.materials.push(module.flatten());
            let screen = effect.screen.then(|| {
                let source = screen_source(&effect.source);
                let layout = &effects.picture_layout.clone();
                effects.checked(device, effect, "screen", || screen_pipeline(device, effect, source, layout, target))
            });
            effects.screens.push(screen.flatten());
        }
        if effects.materials.iter().any(Option::is_some) {
            let maps_layout = maps_layout(device);
            let EffectTarget { scene_layout, frame_layout, shadow_layout, .. } = *target;
            let layout = scene_pipeline_layout(device, scene_layout, frame_layout, shadow_layout, Some(&maps_layout));
            effects.material_layout = Some((layout, maps_layout));
            let map_sets = &mut effects.map_sets;
            let mut named = |material: &MaterialDef| {
                let name = material.effect.as_deref()?;
                let effect = list.iter().position(|effect| effect.name == name)?;
                let set: MapSet = std::array::from_fn(|map| material.maps.get(map).and_then(|name| texture(name)));
                let maps = map_sets.iter().position(|known| *known == set).unwrap_or_else(|| {
                    map_sets.push(set);
                    map_sets.len() - 1
                });
                Some(MaterialEffect { effect, maps })
            };
            effects.by_material =
                assets.iter().map(|asset| asset.model.materials.iter().map(&mut named).collect()).collect();
        }
        effects
    }

    /// Makes the bind group of each set of maps, read through `sampler`; `texture` is the uploaded texture of an index.
    pub(crate) fn bind_maps<'t>(
        &mut self,
        device: &wgpu::Device,
        sampler: &wgpu::Sampler,
        texture: impl Fn(usize) -> Option<&'t wgpu::TextureView>,
    ) {
        let Some((_, layout)) = &self.material_layout else { return };
        // Never written, so it reads zero.
        let blank = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("map a material does not name"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let blank = blank.create_view(&wgpu::TextureViewDescriptor::default());
        let view = |map: Option<usize>| wgpu::BindingResource::TextureView(map.and_then(&texture).unwrap_or(&blank));
        let group = |&[first, second]: &MapSet| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("maps of a material effect"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: view(first) },
                    wgpu::BindGroupEntry { binding: 1, resource: view(second) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
                ],
            })
        };
        self.map_groups = self.map_sets.iter().map(group).collect();
    }

    /// The bind group of the maps `maps` of an [`EffectDraw`].
    pub(crate) fn map_group(&self, maps: usize) -> Option<&wgpu::BindGroup> {
        self.map_groups.get(maps)
    }

    /// What `build` made, or `None` with a warning when the GPU refuses it.
    fn checked<T>(
        &mut self,
        device: &wgpu::Device,
        effect: &ModEffect,
        role: &str,
        build: impl FnOnce() -> T + Send,
    ) -> Option<T>
    where
        T: Send,
    {
        match checked(device, build) {
            Ok(value) => Some(value),
            Err(message) => {
                let fallback = if role == "screen" { "not drawn" } else { "drawn with the game's shading" };
                self.warnings.push(format!(
                    "mod `{}`: shaders/{}.wgsl does not compile as a {role} effect, so it is {fallback}: {message}",
                    effect.mod_id, effect.name
                ));
                None
            }
        }
    }

    /// The effect that draws `draw`'s material, when it compiled: a surface the room's light lights, not the interface,
    /// the speech balloon or the TV shop. The effect's program adds the lights of mods itself.
    fn material_effect(&self, draw: &PreparedDraw<'_, '_>) -> Option<MaterialEffect> {
        if !self.has_materials() || !takes_mod_lights(draw) {
            return None;
        }
        let named = (*self.by_material.get(draw.asset_index)?.get(draw.material_index)?)?;
        self.materials.get(named.effect)?.as_ref().map(|_| named)
    }

    /// How `draw` is drawn with the effect of its material, when it has one that compiled.
    pub(crate) fn of_draw(&self, draw: &PreparedDraw<'_, '_>) -> Option<EffectDraw> {
        let MaterialEffect { effect, maps } = self.material_effect(draw)?;
        Some(EffectDraw { slot: effect_pipeline_index(effect, draw)?, maps })
    }

    /// Whether any material has an effect.
    pub(crate) fn has_materials(&self) -> bool {
        self.material_layout.is_some()
    }

    /// Makes the material pipelines of `draws` that are not in `pipelines` yet, the effects being `list`. An effect the
    /// GPU refuses at this step draws with the game's shading from now on.
    pub(crate) fn add_pipelines(
        &mut self,
        device: &wgpu::Device,
        list: &[ModEffect],
        draws: &[PreparedDraw<'_, '_>],
        pipelines: &mut Vec<EffectPipelines>,
    ) {
        if !self.has_materials() {
            return;
        }
        for draw in draws {
            let Some(MaterialEffect { effect, .. }) = self.material_effect(draw) else { continue };
            let Some(slot) = effect_pipeline_index(effect, draw) else { continue };
            if pipelines.get(slot).is_some_and(|made| made.surface.is_some()) {
                continue;
            }
            let (Some(Some(material)), Some((layout, _))) = (self.materials.get(effect), &self.material_layout) else {
                continue;
            };
            let program = EffectProgram {
                device,
                depth_format: self.depth_format,
                layout,
                module: &material.module,
                outline: material.outline,
                shadows: self.shadows,
                samples: self.samples,
            };
            match checked(device, || program.pipelines(draw)) {
                Ok(Some(made)) => {
                    if pipelines.len() <= slot {
                        pipelines.resize(list.len() * PIPELINES_PER_EFFECT, EffectPipelines::default());
                    }
                    pipelines[slot] = made;
                }
                Ok(None) => {}
                Err(message) => {
                    self.materials[effect] = None;
                    if let Some(effect) = list.get(effect) {
                        self.warnings.push(format!(
                            "mod `{}`: shaders/{}.wgsl cannot draw a material, so it is drawn with the game's shading: \
                             {message}",
                            effect.mod_id, effect.name
                        ));
                    }
                }
            }
        }
    }

    /// The pipeline of the screen effect `effect`, when it compiled.
    pub(crate) fn screen(&self, effect: usize) -> Option<&wgpu::RenderPipeline> {
        self.screens.get(effect)?.as_ref()
    }
}

fn picture_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("room picture of a screen effect"),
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
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

/// The layout of a material's maps (group [`MAPS_GROUP`]): the textures, then their sampler.
fn maps_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry =
        |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
    let texture = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("maps of a material effect"),
        entries: &[
            entry(0, texture),
            entry(1, texture),
            entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
        ],
    })
}

/// The module of a material effect: the author's text first, so the compiler's line numbers are the author's.
fn material_source(author: &str, engine: &str, sample: &str, shadows: bool, mip_bias_milli: i32) -> String {
    let shadows = if shadows { MATERIAL_SHADOWS } else { "" };
    let outline = if has_outline(author) { MATERIAL_OUTLINE } else { "" };
    let bias = format!("{:.3}", f64::from(mip_bias_milli) / f64::from(MILLI));
    let program =
        format!("{MATERIAL}\n{shadows}\n{outline}").replace("__SAMPLE_SOURCE__", sample).replace("__MIP_BIAS__", &bias);
    format!("{author}\n{INPUT}\n{engine}\n{program}")
}

fn screen_source(author: &str) -> String {
    let rows = (FRAME_BLOCK_BYTES as usize / ROW_BYTES).to_string();
    format!("{author}\n{INPUT}\n{}", SCREEN.replace("__FRAME_ROWS__", &rows))
}

fn module(device: &wgpu::Device, effect: &ModEffect, source: String) -> wgpu::ShaderModule {
    let mut label = String::new();
    // Writing to a `String` cannot fail.
    let _ = write!(label, "shaders/{}.wgsl", effect.name);
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(&label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}

/// The screen pipeline draws in the scene pass, so it has that pass's depth target and sample count; it keeps the
/// picture's alpha.
fn screen_pipeline(
    device: &wgpu::Device,
    effect: &ModEffect,
    source: String,
    picture_layout: &wgpu::BindGroupLayout,
    target: &EffectTarget<'_>,
) -> wgpu::RenderPipeline {
    let shader = module(device, effect, source);
    let layouts = [Some(picture_layout), Some(target.frame_layout)];
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("screen effect pipeline layout"),
        bind_group_layouts: &layouts,
        immediate_size: 0,
    });
    let targets = [Some(wgpu::ColorTargetState {
        format: wgpu::TextureFormat::Rgba8Unorm,
        blend: None,
        write_mask: wgpu::ColorWrites::COLOR,
    })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("screen effect"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("oo_vs_screen"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: target.depth_format,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState { count: target.samples, mask: !0, alpha_to_coverage_enabled: false },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("oo_fs_screen"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// What `build` made, or the compiler's message on one line when the device refuses it. It runs on its own thread, with
/// [`COMPILER_STACK`]: the compiler recurses over the author's text, and error scopes cannot catch a stack overflow.
fn checked<T: Send>(device: &wgpu::Device, build: impl FnOnce() -> T + Send) -> Result<T, String> {
    let compile = move || {
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let value = build();
        let validation = block_on(validation.pop());
        let internal = block_on(internal.pop());
        match validation.or(internal) {
            Some(error) => Err(one_line(&error.to_string())),
            None => Ok(value),
        }
    };
    std::thread::scope(|scope| {
        let compiler = std::thread::Builder::new().name("mod shader compiler".into()).stack_size(COMPILER_STACK);
        match compiler.spawn_scoped(scope, compile) {
            Ok(running) => running.join().unwrap_or_else(|_| Err("the compiler panicked".into())),
            Err(error) => Err(format!("the compiler thread did not start: {error}")),
        }
    })
}

/// A compiler's report without its drawing and its excerpts of the source: the lines that say something, joined. Line
/// numbers in it are those of the author's file.
fn one_line(report: &str) -> String {
    let mut line = String::new();
    for part in report.lines().map(|part| part.trim_matches([' ', '│', '┌', '─', '=', '^', '╭', '╰', '·'])) {
        let excerpt = part.split_once('│').is_some_and(|(number, _)| number.trim().parse::<u32>().is_ok());
        let internal = part.starts_with("In Device::") || part.starts_with("naga::") || part == "Caused by:";
        if part.is_empty() || part.ends_with("Error") || excerpt || internal {
            continue;
        }
        let part = part.strip_prefix("Shader validation error: ").unwrap_or(part);
        let part = match part.split_once("' parsing error: ") {
            Some((head, error)) if head.starts_with("Shader '") => error,
            _ => part,
        };
        // The report repeats a validation error once for each level of its causes.
        if line.split("; ").any(|said| said == part) {
            continue;
        }
        if !line.is_empty() {
            line.push_str("; ");
        }
        line.push_str(part);
    }
    if let Some((end, _)) = line.char_indices().nth(MESSAGE_CHARS) {
        line.truncate(end);
        line.push_str("...");
    }
    line
}

/// `source` with every name it declares at module scope prefixed with [`PREFIX`], so the engine's names cannot clash with
/// an author's.
fn prefixed(source: &str) -> String {
    let mut names = HashSet::new();
    let (mut depth, mut declaring, mut angle) = (0usize, false, 0usize);
    for line in source.lines() {
        let code = line.split_once("//").map_or(line, |(code, _)| code);
        for token in tokens(code) {
            match token {
                "{" => depth += 1,
                "}" => depth = depth.saturating_sub(1),
                "fn" | "struct" | "const" | "var" | "override" | "alias" if depth == 0 => declaring = true,
                "<" if declaring => angle += 1,
                ">" if declaring => angle = angle.saturating_sub(1),
                _ if declaring && angle == 0 && token.starts_with(is_word) => {
                    names.insert(token);
                    declaring = false;
                }
                _ => {}
            }
        }
    }
    let mut out = String::with_capacity(source.len() + source.len() / 4);
    for token in tokens(source) {
        if names.contains(token) {
            out.push_str(PREFIX);
        }
        out.push_str(token);
    }
    out
}

fn is_word(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// The words and every other character of `text`, one token each, nothing dropped.
fn tokens(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let first = rest.chars().next()?;
        let length = if is_word(first) { rest.find(|c| !is_word(c)).unwrap_or(rest.len()) } else { first.len_utf8() };
        let (token, tail) = rest.split_at(length);
        rest = tail;
        Some(token)
    })
}

#[cfg(test)]
mod tests {
    use openosaka_content::model::{
        GeometryDef, MaterialDef, MeshDef, ModelAsset, PrimitiveMode, ShaderKind, SubmeshDef,
    };
    use openosaka_content::{Origin, vertex_layout};
    use openosaka_scene::scene::{CanvasPlace, QueuePass, ShaderFamily, VertexSource};
    use wgpu::util::DeviceExt;

    use super::*;
    use crate::constants::{DRAW_BLOCK_BYTES, PALETTE_BYTES};
    use crate::pipelines::{SceneLights, create_scene_pipelines, frame_bind_layout, pipeline_index, scene_bind_layout};

    /// The side of the square targets the test draws into.
    const SIDE: u32 = 8;
    /// The ambient colour the test's quad is lit by, so its default colour.
    const AMBIENT: [f32; 4] = [0.2, 0.4, 0.8, 0.0];
    /// The row of `FrameConstants` with the number of lights of mods, after the eight lights of the room.
    const MOD_COUNT_ROW: usize = 4 + 8 * 3;

    fn effect(name: &str, source: &str, material: bool) -> ModEffect {
        ModEffect { name: name.into(), mod_id: "neon".into(), source: source.into(), material, screen: !material }
    }

    fn asset(effect: Option<&str>) -> (Asset, MaterialDef) {
        let material = MaterialDef {
            name: "glow".into(),
            shader: ShaderKind::Static,
            source_type: 1,
            resource: String::new(),
            source_resource: String::new(),
            rgba: [1.0; 4],
            extra: None,
            bone_names: Vec::new(),
            cloth: None,
            texture_name: None,
            effect: effect.map(str::to_owned),
            maps: vec!["SHADE".into(), "ABSENT".into()],
        };
        let model = ModelAsset {
            name: "panel".into(),
            nodes: Vec::new(),
            transforms: Vec::new(),
            materials: vec![material.clone()],
            geometries: Vec::new(),
            meshes: Vec::new(),
            roots: Vec::new(),
            textures: Vec::new(),
            physics: None,
            lights: Vec::new(),
        };
        let asset = Asset {
            name: "panel".into(),
            layer: Origin::Mod("neon".into()),
            model,
            resources: Vec::new(),
            material_bones: Vec::new(),
            material_resources: Vec::new(),
            geometry_bounds: Vec::new(),
        };
        (asset, material)
    }

    /// The bytes of the uniform block of `rows` rows of four floats.
    fn rows(rows: &[[f32; 4]]) -> Vec<u8> {
        rows.iter().flatten().flat_map(|value| value.to_ne_bytes()).collect()
    }

    /// The objects the quad is drawn with: the groups of the draw and of the frame, its buffers and targets.
    struct Stage {
        context: crate::GpuContext,
        scene_layout: wgpu::BindGroupLayout,
        frame_layout: wgpu::BindGroupLayout,
        draw_group: wgpu::BindGroup,
        /// The draw with a material of half white.
        grey_group: wgpu::BindGroup,
        frame_group: wgpu::BindGroup,
        /// The frame with a red light of a mod far in front of the quad.
        lit_group: wgpu::BindGroup,
        /// The frame with a white light of a mod there, as strong as one gets.
        glaring_group: wgpu::BindGroup,
        vertices: wgpu::Buffer,
        indices: wgpu::Buffer,
    }

    fn stage() -> Stage {
        let context = crate::tests::headless((SIDE, SIDE)).0;
        let device = &context.device;
        let uniform = |contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents,
                usage: wgpu::BufferUsages::UNIFORM,
            })
        };
        // The `DrawBlock` of the scene programs: identity matrix, white material, the ambient, a light in front.
        let mut block = [[0.0; 4]; DRAW_BLOCK_BYTES as usize / ROW_BYTES];
        for (axis, row) in block.iter_mut().take(4).enumerate() {
            row[axis] = 1.0;
        }
        block[4] = [1.0; 4];
        block[5] = AMBIENT;
        block[6] = [0.0, 0.0, 100.0, 1.0];
        block[7] = [1.0, 0.0, 0.0, 0.0];
        block[8] = [0.0, 1.0, 0.0, 0.0];
        block[10] = [1.0, 1.0, 0.0, 0.0];
        for (axis, row) in block.iter_mut().skip(12).take(3).enumerate() {
            row[axis] = 1.0;
        }
        // The `FrameConstants`: no raster shift, gain 1, a black light of alpha 1, the screen effect half eased in.
        let mut frame = [[0.0; 4]; FRAME_BLOCK_BYTES as usize / ROW_BYTES];
        frame[0] = [0.0, 0.0, 1.0, 0.0];
        frame[1] = [1.0; 4];
        frame[2] = [0.0, 0.5, 1.0, 2.0];
        frame[3] = [1.0; 4];
        frame[4] = [0.0, 0.0, 0.0, 1.0];
        // The light behind the quad, the camera in front of it.
        frame[6] = [0.0, 0.0, -100.0, 1.0];
        frame[FRAME_BLOCK_BYTES as usize / ROW_BYTES - 2] = [0.0, 0.0, 100.0, 0.0];
        frame[FRAME_BLOCK_BYTES as usize / ROW_BYTES - 1] = [1.0, 0.5, 0.0, 0.0];
        let white = device.create_texture_with_data(
            &context.queue,
            &texture_descriptor(wgpu::TextureUsages::TEXTURE_BINDING, 1),
            wgpu::util::TextureDataOrder::LayerMajor,
            &[255; 4],
        );
        let scene_layout = scene_bind_layout(device);
        let frame_layout = frame_bind_layout(device);
        let draw_group = |block: &[[f32; 4]]| {
            let constants = uniform(&rows(block));
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &scene_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: constants.as_entire_binding() },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&white.create_view(&Default::default())),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&create_clamp_sampler(device)),
                    },
                ],
            })
        };
        let white_group = draw_group(&block);
        block[4] = [0.5, 0.5, 0.5, 1.0];
        let grey_group = draw_group(&block);
        let palette = uniform(&vec![0; PALETTE_BYTES as usize]);
        let frame_group = |frame: &[[f32; 4]]| {
            let constants = uniform(&rows(frame));
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &frame_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: constants.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: palette.as_entire_binding() },
                ],
            })
        };
        let unlit = frame_group(&frame);
        frame[MOD_COUNT_ROW] = [f32::from_bits(1), 0.0, 0.0, 0.0];
        frame[MOD_COUNT_ROW + 1] = [0.0, 0.0, 1000.0, 10_000.0];
        frame[MOD_COUNT_ROW + 2] = [0.2, 0.0, 0.0, 0.0];
        let lit_group = frame_group(&frame);
        frame[MOD_COUNT_ROW + 2] = [1.0, 1.0, 1.0, 0.0];
        let glaring_group = frame_group(&frame);
        let vertices = static_vertices(&[[-1.0, -1.0, 0.5], [1.0, -1.0, 0.5], [-1.0, 1.0, 0.5], [1.0, 1.0, 0.5]]);
        let buffer = |contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents, usage })
        };
        let indices: Vec<u8> = [0u16, 1, 2, 3].into_iter().flat_map(u16::to_le_bytes).collect();
        Stage {
            scene_layout,
            frame_layout,
            draw_group: white_group,
            grey_group,
            frame_group: unlit,
            lit_group,
            glaring_group,
            vertices: buffer(&vertices, wgpu::BufferUsages::VERTEX),
            indices: buffer(&indices, wgpu::BufferUsages::INDEX),
            context,
        }
    }

    /// The bytes of static vertices at `positions`, facing the eye.
    fn static_vertices(positions: &[[f32; 3]]) -> Vec<u8> {
        turned_vertices(&positions.iter().map(|&position| (position, [0.0, 0.0, 1.0])).collect::<Vec<_>>())
    }

    /// The bytes of static vertices, each a position and a normal.
    fn turned_vertices(corners: &[([f32; 3], [f32; 3])]) -> Vec<u8> {
        let layout = vertex_layout(0x0803, 32).unwrap();
        let mut vertices = vec![0u8; corners.len() * 32];
        for (vertex, &(position, normal)) in vertices.as_chunks_mut::<32>().0.iter_mut().zip(corners) {
            for (offset, value) in [(layout.position, position), (layout.normal, normal)] {
                for (axis, value) in value.into_iter().enumerate() {
                    let start = offset + axis * 4;
                    vertex[start..start + 4].copy_from_slice(&value.to_le_bytes());
                }
            }
        }
        vertices
    }

    fn texture_descriptor(usage: wgpu::TextureUsages, side: u32) -> wgpu::TextureDescriptor<'static> {
        wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage,
            view_formats: &[],
        }
    }

    impl Stage {
        /// The middle pixel of a cleared target after `encode` draws into it, with a depth target.
        fn pixel(&self, encode: impl FnOnce(&mut wgpu::RenderPass<'_>)) -> [u8; 4] {
            let device = &self.context.device;
            let color = device.create_texture(&texture_descriptor(
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                SIDE,
            ));
            let depth = device.create_texture(&wgpu::TextureDescriptor {
                format: self.context.depth_format,
                ..texture_descriptor(wgpu::TextureUsages::RENDER_ATTACHMENT, SIDE)
            });
            let view = color.create_view(&Default::default());
            let depth_view = depth.create_view(&Default::default());
            let readback = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(256 * SIDE),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let color_attachments = [Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })];
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &color_attachments,
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                encode(&mut pass);
            }
            encoder.copy_texture_to_buffer(
                color.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(SIDE),
                    },
                },
                color.size(),
            );
            self.context.queue.submit([encoder.finish()]);
            readback.slice(..).map_async(wgpu::MapMode::Read, |result| result.unwrap());
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let bytes = readback.slice(..).get_mapped_range().unwrap();
            let at = (SIDE / 2 * 256 + SIDE / 2 * 4) as usize;
            [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]
        }

        fn frame(&self, lit: bool) -> &wgpu::BindGroup {
            if lit { &self.lit_group } else { &self.frame_group }
        }

        /// The triangle strip of a mesh, its vertices, indices and number of them, drawn with the bindings `groups` of the
        /// draw and the frame.
        fn strip(
            &self,
            pipeline: &wgpu::RenderPipeline,
            [draw_group, frame_group]: [&wgpu::BindGroup; 2],
            (vertices, indices, count): (&wgpu::Buffer, &wgpu::Buffer, u32),
        ) -> [u8; 4] {
            self.pixel(|pass| {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, draw_group, &[0]);
                pass.set_bind_group(1, frame_group, &[0]);
                pass.set_vertex_buffer(0, Some(vertices.slice(..)));
                pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint16);
                pass.draw_indexed(0..count, 0, 0..1);
            })
        }

        /// One draw of parallel surfaces over the whole target, in the order of `behind`, how far each lies behind the
        /// first in depth. They lean away from the eye, 0.1 of depth per pixel, as a surface does near its silhouette.
        fn surfaces(&self, pipeline: &wgpu::RenderPipeline, lit: bool, behind: &[f32]) -> [u8; 4] {
            let corners: Vec<[f32; 3]> = behind
                .iter()
                .flat_map(|behind| {
                    [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
                        .map(|(x, y)| [x, y, 0.5 + 0.4 * x + behind])
                })
                .collect();
            // Repeated corners join the strips without a triangle between them.
            let indices: Vec<u16> = (0..behind.len() as u16)
                .flat_map(|surface| [0, 0, 1, 2, 3, 3].map(|corner| surface * 4 + corner))
                .collect();
            let buffer = |contents: &[u8], usage| {
                let descriptor = wgpu::util::BufferInitDescriptor { label: None, contents, usage };
                self.context.device.create_buffer_init(&descriptor)
            };
            let vertices = buffer(&static_vertices(&corners), wgpu::BufferUsages::VERTEX);
            let bytes: Vec<u8> = indices.iter().flat_map(|index| index.to_le_bytes()).collect();
            let count = indices.len() as u32;
            self.strip(
                pipeline,
                [&self.draw_group, self.frame(lit)],
                (&vertices, &buffer(&bytes, wgpu::BufferUsages::INDEX), count),
            )
        }

        /// The middle pixel of `vertices`, a strip of four, drawn as a draw with the effect `source` is: the surface, then
        /// its outline. The first map of its material is a texture of the colour `[10, 20, 30, 40]`.
        fn drawn_with(&self, source: &str, vertices: &[u8]) -> [u8; 4] {
            let device = &self.context.device;
            let list = [effect("neon--test", source, true)];
            let (asset, material) = asset(Some("neon--test"));
            let texture = |name: &str| (name == "SHADE").then_some(0);
            let mut effects = Effects::new(device, &list, &[asset], &texture, &self.target(), true);
            let shade = device.create_texture_with_data(
                &self.context.queue,
                &texture_descriptor(wgpu::TextureUsages::TEXTURE_BINDING, 1),
                wgpu::util::TextureDataOrder::LayerMajor,
                &[10, 20, 30, 40],
            );
            let shade = shade.create_view(&Default::default());
            effects.bind_maps(device, &create_clamp_sampler(device), |_| Some(&shade));
            let mut pipelines = Vec::new();
            let how = with_draw(&material, 0, |draw| {
                effects.add_pipelines(device, &list, std::slice::from_ref(draw), &mut pipelines);
                effects.of_draw(draw).expect("the effect compiles")
            });
            assert_eq!(effects.warnings, Vec::<String>::new());
            let descriptor =
                wgpu::util::BufferInitDescriptor { label: None, contents: vertices, usage: wgpu::BufferUsages::VERTEX };
            let vertices = device.create_buffer_init(&descriptor);
            self.pixel(|pass| {
                pass.set_bind_group(0, &self.draw_group, &[0]);
                pass.set_bind_group(1, &self.frame_group, &[0]);
                pass.set_bind_group(MAPS_GROUP, effects.map_group(how.maps), &[]);
                pass.set_vertex_buffer(0, Some(vertices.slice(..)));
                pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
                let made = &pipelines[how.slot];
                for pipeline in made.surface.iter().chain(&made.outline) {
                    pass.set_pipeline(pipeline);
                    pass.draw_indexed(0..4, 0, 0..1);
                }
            })
        }

        fn target(&self) -> EffectTarget<'_> {
            EffectTarget {
                depth_format: self.context.depth_format,
                samples: 1,
                mip_bias_milli: 0,
                scene_layout: &self.scene_layout,
                frame_layout: &self.frame_layout,
                shadow_layout: None,
            }
        }
    }

    /// Runs `then` with a prepared draw of a static quad with `material`, lit by the light set `light_index`.
    fn with_draw<T>(material: &MaterialDef, light_index: usize, then: impl FnOnce(&PreparedDraw<'_, '_>) -> T) -> T {
        let geometry = GeometryDef {
            name: "quad".into(),
            vertex_count: 4,
            vertex_bytes: Vec::new(),
            index_bytes: Vec::new(),
            index_count: 4,
            mode: PrimitiveMode::TriangleStrip,
            stride: 32,
            mask: 0x0803,
        };
        let submesh =
            SubmeshDef { material: "glow".into(), geometry: "quad".into(), material_index: 0, geometry_index: 0 };
        let mesh = MeshDef { name: "panel".into(), submeshes: vec![submesh.clone()] };
        then(&PreparedDraw {
            queue_sequence: 0,
            blend_queue_id: None,
            material_sequence: 0,
            context_slot: 0,
            pass: QueuePass::Primary,
            bucket: 0,
            source_mesh_name: "panel",
            source_transform_name: "panel",
            asset_index: 0,
            mesh_index: 0,
            submesh_index: 0,
            geometry_index: 0,
            material_index: 0,
            mesh: &mesh,
            submesh: &submesh,
            geometry: &geometry,
            material,
            primitive_type: 5,
            first_index: 0,
            index_count: 4,
            vertex_count: 4,
            primitive_count: 2,
            vertex_source: VertexSource::Model,
            cloth_index: None,
            shader_family: ShaderFamily::Static,
            depth_write: true,
            texture_resource_name: None,
            texture_frame: 0,
            texture_frame_id: 0,
            matrix_register_base: 0,
            matrix_rows: [[0.0; 4]; 4],
            perspective_projection: false,
            place: CanvasPlace::Canvas,
            world: [0.0; 16],
            palette_rows: 0..0,
            material_rgba: [1.0; 4],
            material_extra: None,
            source_flags: [0; 3],
            ambient: AMBIENT,
            uv_rows: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]],
            light_index,
            object_light_position: [0.0; 4],
            generated: false,
            balloon_tip: None,
        })
    }

    /// A shader reads the maps of its material, zero for one the content lacks, and where the surface, the camera and the
    /// room's light are.
    #[test]
    fn a_material_effect_reads_its_maps_and_the_directions_of_the_surface() {
        let stage = stage();
        let quad = static_vertices(&[[-1.0, -1.0, 0.5], [1.0, -1.0, 0.5], [-1.0, 1.0, 0.5], [1.0, 1.0, 0.5]]);
        for (name, body, expected) in [
            ("maps", "vec4<f32>(map1(in.uv).rg, map2(in.uv).b, 1.0)", [10, 20, 0, 255]),
            ("directions", "vec4<f32>(in.normal.z, in.view.z, -in.light.z, 1.0)", [255; 4]),
            ("light", "vec4<f32>(in.dim.r, in.bright.g, in.surface.b * in.shadow, 1.0)", [51, 102, 255, 255]),
        ] {
            let source = format!("fn effect(in: Effect) -> vec4<f32> {{ return {body}; }}");
            assert_eq!(stage.drawn_with(&source, &quad), expected, "{name}");
        }
    }

    /// The outline is `OUTLINE_WIDTH` wider than the surface along its normals, and only on the faces turned away.
    #[test]
    fn an_outline_is_drawn_past_the_edge_of_the_faces_turned_away() {
        let stage = stage();
        // The left part of the target, its normals pointing out of its sides.
        let (left, right) = ([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let away = [
            ([-0.2, -1.0, 0.5], right),
            ([-1.0, -1.0, 0.5], left),
            ([-0.2, 1.0, 0.5], right),
            ([-1.0, 1.0, 0.5], left),
        ];
        let towards = [away[1], away[0], away[3], away[2]];
        for (name, corners, width, expected) in [
            ("wide enough to reach the middle", away, "0.5", [255, 0, 0, 255]),
            ("too thin", away, "0.1", [0, 0, 0, 255]),
            ("faces towards the camera", towards, "0.5", [0, 0, 0, 255]),
        ] {
            let source = format!(
                "const OUTLINE_WIDTH: f32 = {width};\n\
                 fn effect(in: Effect) -> vec4<f32> {{ return vec4<f32>(0.0, 1.0, 0.0, 1.0); }}\n\
                 fn outline(in: Effect) -> vec4<f32> {{ return vec4<f32>(1.0, 0.0, 0.0, 1.0); }}"
            );
            assert_eq!(stage.drawn_with(&source, &turned_vertices(&corners)), expected, "{name}");
        }
    }

    /// A light of a mod lights the surface that shows, once: not the one just behind it, whichever is drawn first. It
    /// adds to the game's light up to the surface's own colour, as that light does.
    #[test]
    fn a_mod_light_lights_only_the_nearest_surface_up_to_its_own_colour() {
        let stage = stage();
        let pipelines = create_scene_pipelines(
            &stage.context.device,
            stage.context.depth_format,
            &stage.scene_layout,
            &stage.frame_layout,
            0,
            None,
            &[1],
            &[false],
            SceneLights::Mods,
        )
        .remove(0);
        // Room and static are the first two families, each with depth read and then write.
        let pipeline = &pipelines[3];
        // The ambient colour, and the light's 0.2 of red almost undimmed: the surface faces it from a tenth of its reach.
        let alone = stage.surfaces(pipeline, true, &[0.0]);
        assert!((98..=102).contains(&alone[0]), "lit once: {alone:?}");
        assert_eq!(alone[1..], [102, 204, 255], "and only in the light's colour");
        assert_eq!(stage.surfaces(pipeline, false, &[0.0]), [51, 102, 204, 255], "no light, the game's shading");
        for behind in [[0.0, 0.01], [0.01, 0.0]] {
            assert_eq!(stage.surfaces(pipeline, true, &behind), alone, "surfaces drawn in the order {behind:?}");
        }
        let grey = [&stage.grey_group, &stage.glaring_group];
        let glaring = stage.strip(pipeline, grey, (&stage.vertices, &stage.indices, 4));
        assert!(glaring[..3].iter().all(|channel| (127..=128).contains(channel)), "a grey stays grey: {glaring:?}");
    }

    /// A material effect replaces the colour the game would draw, which it is given, and a screen effect the room
    /// picture; a shader that does not compile says so once and leaves the default, and the setting off draws none.
    #[test]
    fn effects_change_pixels_and_broken_or_disabled_ones_leave_the_default() {
        let stage = stage();
        let device = &stage.context.device;
        let list = [
            effect("neon--swap", "fn effect(in: Effect) -> vec4<f32> { return vec4<f32>(in.color.bgr, 1.0); }", true),
            effect("neon--broken", "fn effect(in: Effect) -> vec4<f32> { return nothing; }", true),
            effect(
                "neon--flip",
                "fn effect(in: Effect) -> vec4<f32> { return vec4<f32>(mix(room(in.uv).rgb, vec3<f32>(1.0), \
                 in.fade), 1.0); }",
                false,
            ),
            effect("neon--gone", "fn effect(in: Effect) -> vec4<f32> { discard; return in.color; }", true),
        ];
        let defaults = create_scene_pipelines(
            device,
            stage.context.depth_format,
            &stage.scene_layout,
            &stage.frame_layout,
            0,
            None,
            &[1],
            &[false],
            SceneLights::Source,
        )
        .remove(0);
        let drawn = |name: &str, enabled: bool, lit: bool, light_index: usize| {
            let (asset, material) = asset(Some(name));
            let mut effects = Effects::new(device, &list, &[asset], &|_| None, &stage.target(), enabled);
            effects.bind_maps(device, &create_clamp_sampler(device), |_| None);
            let mut pipelines = Vec::new();
            let pixel = with_draw(&material, light_index, |draw| {
                effects.add_pipelines(device, &list, std::slice::from_ref(draw), &mut pipelines);
                let effect = effects.of_draw(draw);
                let made = effect.and_then(|effect| pipelines.get(effect.slot)?.surface.as_ref());
                let maps = effect.and_then(|effect| effects.map_group(effect.maps));
                stage.pixel(|pass| {
                    pass.set_pipeline(made.unwrap_or(&defaults[pipeline_index(draw)]));
                    pass.set_bind_group(0, &stage.draw_group, &[0]);
                    pass.set_bind_group(1, stage.frame(lit), &[0]);
                    if maps.is_some() {
                        pass.set_bind_group(MAPS_GROUP, maps, &[]);
                    }
                    pass.set_vertex_buffer(0, Some(stage.vertices.slice(..)));
                    pass.set_index_buffer(stage.indices.slice(..), wgpu::IndexFormat::Uint16);
                    pass.draw_indexed(0..4, 0, 0..1);
                })
            });
            (pixel, effects)
        };

        let (default, _) = drawn("neon--swap", false, false, 0);
        assert_eq!(default, [51, 102, 204, 255], "the setting off draws the game's shading");
        let (swapped, effects) = drawn("neon--swap", true, false, 0);
        assert_eq!(swapped, [204, 102, 51, 255], "the effect replaces the colour");
        assert_eq!(effects.warnings.len(), 1, "only the broken shader: {:?}", effects.warnings);
        let warning = &effects.warnings[0];
        assert!(warning.starts_with("mod `neon`: shaders/neon--broken.wgsl does not compile"), "{warning}");
        assert!(warning.contains("nothing") && !warning.contains('\n'), "{warning}");
        assert_eq!(drawn("neon--broken", true, false, 0).0, default, "a broken shader leaves the default");

        // The lights of mods are in the colour the effect is given, and a pixel it discards gets none either.
        let (swapped_lit, _) = drawn("neon--swap", true, true, 0);
        assert!(swapped_lit[2] > swapped[2] + 40, "the red light, swapped to blue: {swapped_lit:?} and {swapped:?}");
        assert_eq!(drawn("neon--gone", true, true, 0).0, [0, 0, 0, 255], "nothing of a discarded pixel is lit");
        // Light set 2 is the TV shop's.
        assert_eq!(drawn("neon--swap", true, false, 2).0, default, "no effect in the TV shop");

        // The screen effect reads the picture, a plain colour here, and whitens it by the fade of one half.
        let picture = device.create_texture_with_data(
            &stage.context.queue,
            &texture_descriptor(wgpu::TextureUsages::TEXTURE_BINDING, 1),
            wgpu::util::TextureDataOrder::LayerMajor,
            &[65, 1, 201, 255],
        );
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &effects.picture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&picture.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&effects.sampler) },
            ],
        });
        let screen = effects.screen(2).expect("the screen effect compiles");
        let whitened = stage.pixel(|pass| {
            pass.set_pipeline(screen);
            pass.set_bind_group(0, &bindings, &[]);
            pass.set_bind_group(1, &stage.frame_group, &[0]);
            pass.draw(0..3, 0..1);
        });
        // The alpha is the target's own, cleared opaque.
        assert_eq!(whitened, [160, 128, 228, 255]);
        assert!(Effects::new(device, &list, &[], &|_| None, &stage.target(), false).screen(2).is_none());
    }

    /// With room shadows the effect takes the colour the shadow program computes: it must compile there too.
    #[test]
    fn a_material_effect_compiles_with_room_shadows() {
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
            return;
        }
        let device = &context.device;
        let shadow = crate::shadow::shadow_bind_layout(device);
        let (scene, frame) = (scene_bind_layout(device), frame_bind_layout(device));
        let target = EffectTarget {
            depth_format: context.depth_format,
            samples: 1,
            mip_bias_milli: -500,
            scene_layout: &scene,
            frame_layout: &frame,
            shadow_layout: Some(&shadow),
        };
        let source = "const OUTLINE_WIDTH: f32 = 0.1; fn outline(in: Effect) -> vec4<f32> { return in.color; } \
                      fn effect(in: Effect) -> vec4<f32> { return in.color * in.shadow + map1(in.uv); }";
        let list = [effect("neon--swap", source, true)];
        let (asset, material) = asset(Some("neon--swap"));
        let mut effects = Effects::new(device, &list, &[asset], &|_| None, &target, true);
        let mut pipelines = Vec::new();
        with_draw(&material, 0, |draw| {
            effects.add_pipelines(device, &list, std::slice::from_ref(draw), &mut pipelines);
        });
        assert!(pipelines.iter().any(|made| made.surface.is_some() && made.outline.is_some()));
        assert_eq!(effects.warnings, Vec::<String>::new());
        assert!(effects.has_materials());
    }

    #[test]
    fn the_engines_module_scope_names_are_prefixed() {
        let out = prefixed(
            "struct Light { rgba: vec4<f32> }\n@group(0) var<uniform> draw: Light;\n// fn comment\nfn lit(a: f32) -> \
             f32 {\n    let draw_x = draw.rgba.x + a;\n    return lit(draw_x);\n}",
        );
        assert_eq!(
            out,
            "struct oo_Light { rgba: vec4<f32> }\n@group(0) var<uniform> oo_draw: oo_Light;\n// fn comment\nfn oo_lit(a: \
             f32) -> f32 {\n    let draw_x = oo_draw.rgba.x + a;\n    return oo_lit(draw_x);\n}"
        );
    }
}
