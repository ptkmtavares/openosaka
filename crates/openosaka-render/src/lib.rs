//! Shared native renderer for prepared, source-derived Osaka scenes.
//!
//! One [`GpuContext`] owns the wgpu instance, adapter and device and uploads the scene (textures, geometry,
//! pipelines) once; each presentation target is a [`Presenter`] drawn through it, so several wallpaper outputs
//! share one GPU copy, and presenters of one context with the same content rectangle share one scene target
//! ([`GpuContext::draw_shared`] draws a frame into it once). Modules:
//! - `layout`: content rectangle, scene layout and canvas region of a surface (pure, tested);
//! - `context`: [`GpuContext`], backend/adapter/device creation, [`GpuProfile`];
//! - `check`: [`GpuCheck`], the search for a backend and adapter whose driver does not crash, in child processes;
//! - `pool`: [`GpuPool`], the contexts of a wallpaper run shared by its outputs;
//! - `presenter`: [`Presenter`], surface configuration, resize, the present pass's source;
//! - `group`: the scene target (multisampled with `graphics.antialiasing`, resolved into a single-sample colour image),
//!   constants and drawn frame of the presenters that share a scene (the same extent, or with
//!   `RenderOptions::share_scene` a larger one of the same shape);
//! - `resources`: `SceneResources`, geometry and texture upload;
//! - `pipelines`: bind layouts, pipelines and vertex layouts;
//! - `look`: the filter, anti-aliasing, sharpening and colour grading applied to the 3D view (FXAA, sharpening and
//!   grading in the present pass, SMAA in passes of its own before it), and the present pass's uniform block;
//! - `constants`: `UniformSlots` (one set per group) and the per-draw constant block;
//! - `uploads`: the buffer writes of a frame, through a staging belt;
//! - `card`: the TV shop's name plate, composed from the offered item's lines and price;
//! - `balloon`: the picture of a speech written out of words;
//! - `text`: text set in the embedded face, which both are composed from;
//! - `draws`: encoding of a scene's draws, and the render bundle that retains them between presents;
//! - `validate`: draw validation against the source contract;
//! - `frame`: `GpuContext::draw` and `draw_shared`; `readback`: `GpuContext::readback_rgba`;
//! - `ui`: the in-game menu's pass, egui's meshes drawn over the finished frame (`GpuContext::draw_with_ui`);
//! - `stage`: the full-size image of a presenter whose scene target is not the size of its rectangle, where the 2D
//!   interface is drawn at the full size (`graphics.render_scale`);
//! - `smaa`: SMAA 1x (`graphics.post_aa = "smaa"`), its three passes and targets, in front of the present pass;
//! - `present_mode`: resolution of requested surface present modes;
//! - `transcode`: bounded parallel texture transcoding;
//! - `splash`: the startup splash window.
//!
//! Depends on `openosaka-scene` (prepared scenes) and `openosaka-config` (`Backend`, `Fit`); no simulation or audio.

mod baked_shadows;
mod balloon;
mod card;
mod check;
mod constants;
mod context;
mod cutout;
/// What the debug tools reach beyond drawing.
pub mod debug;
mod draws;
mod effects;
mod frame;
mod group;
mod layout;
mod look;
mod pipelines;
mod pool;
mod present_mode;
mod presenter;
mod readback;
mod resources;
mod shadow;
mod smaa;
mod splash;
mod stage;
mod text;
mod timing;
mod transcode;
mod ui;
mod uploads;
mod validate;

/// Bytes in one RGBA8 pixel.
pub(crate) const RGBA_BYTES: usize = 4;
/// Alpha byte of an opaque RGBA8 pixel.
pub(crate) const OPAQUE_ALPHA: u8 = 255;

use openosaka_config::{Antialiasing, Settings, TextureCompression};

pub use check::{GpuAttempt, GpuCheck, GpuCheckError, answer, answer_without_window};
pub use context::{
    AdapterKind, AdapterSummary, GpuContext, GpuMemory, GpuProfile, SceneTextures, adapter_listing, adapters,
};
pub use cutout::Cut;
pub use layout::{SceneLayout, canvas_region, present_rect, scene_extent, scene_layout, ui_pixel};
pub use pool::{GpuPool, OutputSettings, PoolError, PooledOutput};
pub use present_mode::PresentModeRequest;
pub use presenter::{Presenter, RenderOptions};
pub use splash::Splash;
pub use ui::UiPaint;
/// The raw-window-handle version wgpu speaks: frontends implement or read window handles through it, so they need no
/// `raw-window-handle` dependency of their own and can never mismatch the renderer's version.
pub use wgpu::rwh;

/// How the scene is uploaded, sampled and multisampled (`mipmaps`, `texture_compression` and `antialiasing` settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneQuality {
    /// Scene textures upload the content's whole mip chain and are sampled trilinearly; UI and mask textures stay
    /// level 0. `false`: every texture is level 0 only, the original's one-level footprint.
    pub mipmaps: bool,
    /// Draw soft shadows from room geometry on the shared scene target.
    pub room_shadows: bool,
    /// Draw the material and screen effects of the mods' shaders.
    pub mod_shaders: bool,
    /// Build the room shadow maps so that `GpuContext::read_shadow_map` can copy them out. Only the debug tools set it;
    /// it adds a copy usage to three textures and changes nothing else.
    pub inspect_shadows: bool,
    /// Time the passes of every frame on the GPU (`GpuContext::last_pass_times`) when the adapter has timestamp queries.
    /// Only the debug tools set it: it asks the device for those features and makes each frame wait for the GPU.
    pub time_passes: bool,
    /// The anisotropic filtering level of the scene sampler, 1 (off) to 16; it applies only with `mipmaps`, because
    /// anisotropy follows the mip chain.
    pub anisotropy: u8,
    /// Thousandths of a mip level added to the level the scene sampler picks (negative is sharper); it applies only
    /// with `mipmaps`.
    pub mip_bias_milli: i32,
    /// Whether textures stored as UASTC may be uploaded as BC7 (on a device that supports it and is not a software
    /// rasterizer) instead of the RGBA8 they decode to.
    pub compression: TextureCompression,
    /// The samples per pixel the scene target is asked for; the context uses the highest count the adapter supports
    /// that does not exceed it ([`GpuContext::samples`]).
    pub antialiasing: Antialiasing,
}

impl SceneQuality {
    /// The original's quality: level 0 only, the pixels the content decodes to and one sample per pixel.
    pub const LEVEL_ZERO: Self = Self {
        mipmaps: false,
        room_shadows: false,
        mod_shaders: false,
        inspect_shadows: false,
        time_passes: false,
        anisotropy: 1,
        mip_bias_milli: 0,
        compression: TextureCompression::Off,
        antialiasing: Antialiasing::Off,
    };

    /// The quality the `[graphics]` settings ask for.
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            mipmaps: settings.graphics.mipmaps,
            room_shadows: settings.graphics.room_shadows,
            mod_shaders: settings.graphics.mod_shaders,
            inspect_shadows: false,
            time_passes: false,
            anisotropy: settings.graphics.anisotropy,
            mip_bias_milli: settings.graphics.mipmap_bias_milli,
            compression: settings.graphics.texture_compression,
            antialiasing: settings.graphics.antialiasing,
        }
    }
}

/// What one `GpuContext::draw` call did: what reached the GPU, and why a frame was skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresentedFrame {
    /// The frame's rendering commands were submitted to the queue.
    pub submitted: bool,
    /// The frame was presented to the surface.
    pub presented: bool,
    /// Surface width in pixels that the frame was drawn for.
    pub width: u32,
    /// Surface height in pixels that the frame was drawn for.
    pub height: u32,
    /// The surface had no area, so nothing was drawn.
    pub skipped_zero_extent: bool,
    /// The surface was occluded, so nothing was drawn.
    pub skipped_occluded: bool,
    /// Acquiring the surface texture timed out, so nothing was drawn.
    pub skipped_timeout: bool,
    /// The surface was outdated: it was reconfigured and this frame skipped; draw again.
    pub skipped_outdated: bool,
    /// The surface texture was usable but suboptimal; the surface is reconfigured after this frame.
    pub suboptimal: bool,
    /// Source draws encoded for this frame, including overlay draws and the 2D interface's at the full size.
    pub source_draw_count: usize,
    /// Fullscreen passes that copy or process the scene into a stage or surface, excluding SMAA's own passes.
    /// An offscreen frame that needs no stage has none.
    pub presentation_draw_count: u8,
}

/// The concrete mode the surface is configured with.
pub type EffectivePresentMode = wgpu::PresentMode;

/// An error from the renderer; the message names the step that failed.
#[derive(Debug)]
pub struct RenderError(String);

impl RenderError {
    pub(crate) fn context(context: impl std::fmt::Display, error: impl std::fmt::Display) -> Self {
        Self(format!("{context}: {error}"))
    }
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RenderError {}

#[cfg(test)]
mod tests {
    use std::sync::{LazyLock, mpsc};

    use openosaka_content::ContentStore;
    use openosaka_rules::Ruleset;
    use openosaka_scene::{
        Catalog,
        camera::CameraInput,
        overlay::shop::{CandidateDisplay, ShopClips, ShopOverlay},
        scene::{AutonomousScene, CameraProjection, SceneAssets, SceneSetup, ShaderFamily},
    };

    use crate::{
        constants::{DRAW_BLOCK_BYTES, FRAME_BLOCK_BYTES, MAX_LIGHTS, write_draw_block, write_frame_constants},
        resources::upload_texture,
    };

    /// The imported content (tier 2): the directory named by `OPENOSAKA_CONTENT`.
    pub(crate) fn content() -> &'static ContentStore {
        static STORE: LazyLock<ContentStore> = LazyLock::new(|| {
            let dir = openosaka_testkit::content();
            ContentStore::open(&dir)
                .unwrap_or_else(|error| panic!("OPENOSAKA_CONTENT={} is not imported content: {error}", dir.display()))
        });
        &STORE
    }

    /// The scene catalog of the built-in rules.
    pub(crate) fn catalog() -> &'static Catalog<'static> {
        static CATALOG: LazyLock<Catalog<'static>> = LazyLock::new(|| Catalog::of(Ruleset::builtin()));
        &CATALOG
    }

    /// The draw block and the frame constants hold the source's registers where the shader's `DrawBlock` and
    /// `FrameConstants` declare them (the offsets are written out here as the shader lays them out), and nothing is written
    /// outside the block, whatever the alignment of the byte storage.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn draw_blocks_and_frame_constants_carry_the_source_registers() {
        with_prepared_scene(true, |_, frame| {
            let overlay_index = frame
                .draws
                .iter()
                .position(|draw| matches!(draw.shader_family, ShaderFamily::OverlayStatic | ShaderFamily::OverlayRoom))
                .unwrap();
            let mut draw = frame.draws.make_mut().swap_remove(overlay_index);
            draw.matrix_rows = std::array::from_fn(|row| [20.0 + row as f32; 4]);
            draw.material_rgba = [1.25, -0.0, 3.5, 4.75];
            draw.ambient = [0.25, 0.5, 0.75, 1.0];
            draw.material_extra = Some([1.0, 2.0, 3.0, 4.0]);
            draw.object_light_position = [5.0, 6.0, 7.0, 8.0];
            draw.uv_rows = [[9.0, 10.0, 11.0, 12.0], [13.0, 14.0, 15.0, 16.0]];
            let mut light = frame.lights[0];
            light.rgba = [30.0; 4];
            light.view_position = [31.0; 4];
            light.world_position = [32.0; 4];
            frame.lights = vec![frame.lights[0], light].into();
            frame.palette_rows = (0..28)
                .map(|index| std::array::from_fn(|row| [100.0 + (index * 3 + row) as f32; 4]))
                .collect::<Vec<_>>()
                .into();
            let words = |bytes: &[u8]| -> Vec<u32> {
                bytes.as_chunks::<4>().0.iter().map(|&word| u32::from_ne_bytes(word)).collect()
            };
            let floats = |bytes: &[u8]| -> Vec<f32> { words(bytes).into_iter().map(f32::from_bits).collect() };

            for (first_entry, light_index, clip_scale) in [(0, 0, [1.0; 2]), (5, 1, [0.75, 1.0]), (27, 1, [1.0, 0.5])] {
                draw.palette_rows = first_entry..first_entry + 1;
                draw.light_index = light_index;
                let mut storage = vec![0xa5; (DRAW_BLOCK_BYTES as usize).next_multiple_of(256) + 4];
                let offset = (0..4)
                    .find(|offset| !(storage.as_ptr() as usize + offset).is_multiple_of(std::mem::align_of::<f32>()))
                    .unwrap();
                let slot = &mut storage[offset..offset + 256];
                write_draw_block(slot, frame, &draw, clip_scale, 0, Default::default()).unwrap();
                let block = &storage[offset..offset + DRAW_BLOCK_BYTES as usize];
                let row = |index: usize| floats(&block[index * 16..index * 16 + 16]);
                let context = format!("palette {first_entry}, light {light_index}");
                for matrix_row in 0..4 {
                    assert_eq!(
                        row(matrix_row),
                        vec![20.0 + matrix_row as f32; 4],
                        "{context}: matrix row {matrix_row}"
                    );
                }
                assert_eq!(
                    row(4).iter().map(|value| value.to_bits()).collect::<Vec<_>>(),
                    [1.25f32, -0.0, 3.5, 4.75].map(f32::to_bits)
                );
                assert_eq!(row(5), [1.25, 2.5, 3.75, 5.0], "{context}: ambient plus the material extra");
                assert_eq!(row(6), [5.0, 6.0, 7.0, 8.0], "{context}: object light");
                assert_eq!(row(7), [9.0, 10.0, 11.0, 12.0], "{context}: uv row 0");
                assert_eq!(row(8), [13.0, 14.0, 15.0, 16.0], "{context}: uv row 1");
                assert_eq!(
                    words(&block[144..160]),
                    [first_entry as u32 * 3, light_index as u32, 0, 0],
                    "{context}: indices"
                );
                assert_eq!(row(10), [clip_scale[0], clip_scale[1], 0.0, 1.0], "{context}: clip-space scale");
                assert!(storage[..offset].iter().all(|byte| *byte == 0xa5));
                assert!(
                    storage[offset + DRAW_BLOCK_BYTES as usize..].iter().all(|byte| *byte == 0xa5),
                    "the rest of the slot"
                );
            }

            let origin = [0.125, -0.25, 0.0, 0.0];
            let mut constants = vec![0xa5; FRAME_BLOCK_BYTES as usize];
            write_frame_constants(&mut constants, frame, origin, [1.0, 2.0, 3.0]).unwrap();
            let at = |byte: usize| floats(&constants[byte..byte + 16]);
            assert_eq!(at(0), origin);
            assert_eq!(at(16), [1.0; 4], "c74");
            assert_eq!(at(32), [0.0, 0.5, 1.0, 2.0], "c75");
            assert_eq!(at(48), [1.0; 4], "c76");
            assert_eq!(
                [at(64), at(80), at(96)],
                [frame.lights[0].rgba, frame.lights[0].view_position, frame.lights[0].world_position]
            );
            assert_eq!([at(112), at(128), at(144)], [[30.0; 4], [31.0; 4], [32.0; 4]]);

            frame.lights = vec![frame.lights[0]; MAX_LIGHTS + 1].into();
            assert!(write_frame_constants(&mut constants, frame, origin, [0.0; 3]).is_err(), "too many lights");
        });
    }

    /// Every render input a setting feeds is read from its own field: none is swapped, dropped or left at a default.
    #[test]
    fn render_inputs_are_built_from_their_own_settings() {
        use crate::{RenderOptions, SceneQuality};
        use openosaka_config::{Antialiasing, PostAa, Settings, TextureCompression, UpscaleFilter};
        let mut settings = Settings::default();
        settings.graphics.mipmaps = true;
        settings.graphics.room_shadows = true;
        settings.graphics.mod_shaders = false;
        settings.graphics.anisotropy = 8;
        settings.graphics.mipmap_bias_milli = -250;
        settings.graphics.texture_compression = TextureCompression::Off;
        settings.graphics.antialiasing = Antialiasing::Msaa4;
        settings.graphics.render_scale_milli = 640;
        settings.graphics.upscale_filter = UpscaleFilter::Bicubic;
        settings.graphics.post_aa = PostAa::Fxaa;
        settings.graphics.sharpen_percent = 35;
        settings.color.brightness_percent = 90;
        settings.color.ui_brightness_percent = 80;
        settings.color.gamma_milli = 1800;
        settings.color.contrast_percent = 120;
        settings.color.saturation_percent = 70;
        settings.frame.latency = 3;
        assert_eq!(
            SceneQuality::from_settings(&settings),
            SceneQuality {
                mipmaps: true,
                room_shadows: true,
                mod_shaders: false,
                inspect_shadows: false,
                time_passes: false,
                anisotropy: 8,
                mip_bias_milli: -250,
                compression: TextureCompression::Off,
                antialiasing: Antialiasing::Msaa4,
            }
        );
        assert_eq!(
            RenderOptions::from_settings(&settings),
            RenderOptions {
                scale_milli: 640,
                brightness_percent: 90,
                ui_brightness_percent: 80,
                upscale_filter: UpscaleFilter::Bicubic,
                post_aa: PostAa::Fxaa,
                sharpen_percent: 35,
                gamma_milli: 1800,
                contrast_percent: 120,
                saturation_percent: 70,
                share_scene: false,
                own_scene: false,
                latency: 3,
            }
        );
        assert!(RenderOptions::for_wallpaper(&settings).share_scene);
        settings.graphics.post_aa = PostAa::Smaa;
        assert_eq!(RenderOptions::from_settings(&settings).post_aa, PostAa::Smaa);
    }

    /// Level `level` of `texture` read back as tightly packed RGBA8.
    pub(crate) fn level_readback(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        level: u32,
        extent: (u32, u32),
    ) -> Vec<u8> {
        let row = (extent.0 * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mip level readback"),
            size: u64::from(row * extent.1),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(extent.1),
                },
            },
            wgpu::Extent3d { width: extent.0, height: extent.1, depth_or_array_layers: 1 },
        );
        queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        let (tx, rx) = mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            tx.send(result).unwrap();
        });
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).unwrap();
        rx.recv().unwrap().unwrap();
        let mapped = slice.get_mapped_range().unwrap();
        let packed = mapped.chunks(row as usize).flat_map(|line| &line[..(extent.0 * 4) as usize]).copied().collect();
        drop(mapped);
        readback.unmap();
        packed
    }

    /// A two-row texture stretched over eight rows by the presentation pass reads its edge rows as themselves: the clamp
    /// sampler does not blend the first row with the last, as a repeating sampler does.
    #[test]
    fn the_clamp_sampler_reads_the_edge_rows_as_themselves() {
        use crate::{
            pipelines::{PresentKind, create_present_group, create_present_pipeline},
            stage::present_pass,
        };
        let (context, _presenter) = crate::GpuContext::headless(
            (1, 8),
            openosaka_config::Backend::Auto,
            crate::GpuProfile::Wallpaper,
            &openosaka_config::Gpu::Auto,
            crate::SceneQuality::LEVEL_ZERO,
        )
        .expect("an adapter, hardware or software");
        let (device, queue) = (&context.device, &context.queue);
        let red_over_blue =
            openosaka_content::DecodedTexture { width: 1, height: 2, mips: vec![vec![255, 0, 0, 255, 0, 0, 255, 255]] };
        let source = upload_texture(device, queue, &device.limits(), "edges", &red_over_blue, false).unwrap();
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("clamp sampler target"),
            size: wgpu::Extent3d { width: 1, height: 8, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let rect = (0, 0, 1, 8);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("present test shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/present.wgsl").into()),
        });
        let pipeline = create_present_pipeline(
            device,
            wgpu::TextureFormat::Rgba8Unorm,
            &context.present_layout,
            &shader,
            PresentKind::Resample,
        );
        let group = create_present_group(
            device,
            &context.present_layout,
            &context.present_sampler,
            &source.view,
            rect,
            &crate::look::PresentLook::default(),
        );
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        present_pass(
            &mut encoder,
            &target.create_view(&wgpu::TextureViewDescriptor::default()),
            &pipeline,
            &group,
            rect,
        );
        queue.submit([encoder.finish()]);
        let rows = level_readback(device, queue, &target, 0, (1, 8));
        let close = |got: &[u8], want: [u8; 4]| got.iter().zip(want).all(|(got, want)| got.abs_diff(want) <= 2);
        for row in [0, 1] {
            assert!(close(&rows[row * 4..][..4], [255, 0, 0, 255]), "row {row} is the first row: {rows:?}");
        }
        for row in [6, 7] {
            assert!(close(&rows[row * 4..][..4], [0, 0, 255, 255]), "row {row} is the last row: {rows:?}");
        }
    }

    /// Shop/ending/menu images and the white mask image stay level 0 whatever `mipmaps` says; scene textures do not.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn ui_and_mask_textures_are_flagged_level_zero_and_scene_textures_are_not() {
        let catalog = catalog();
        let names: Vec<_> = catalog
            .autonomous_models()
            .iter()
            .chain(catalog.shop_models())
            .chain(catalog.ending_models())
            .copied()
            .collect();
        let assets = SceneAssets::resolve(content(), catalog, &names).unwrap();
        let flagged =
            |name: &str| assets.textures.iter().find(|texture| texture.name == name).map(|texture| texture.ui);
        assert_eq!(flagged("WHITETEX"), Some(true));
        for asset in assets
            .assets
            .iter()
            .filter(|asset| catalog.shop_models().iter().chain(catalog.ending_models()).any(|name| *name == asset.name))
        {
            for &frame in asset.resources.iter().flat_map(|resource| &resource.frames) {
                assert!(assets.textures[frame].ui, "{}: {}", asset.name, assets.textures[frame].name);
            }
        }
        let room = assets.assets.iter().find(|asset| asset.name == "ROOM").unwrap();
        for &frame in room.resources.iter().flat_map(|resource| &resource.frames) {
            assert!(
                !assets.textures[frame].ui || assets.textures[frame].name == "WHITETEX",
                "{}",
                assets.textures[frame].name
            );
        }
        let osaka = assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap();
        for &frame in osaka.resources.iter().flat_map(|resource| &resource.frames) {
            assert!(!assets.textures[frame].ui, "{}", assets.textures[frame].name);
        }
        assert!(assets.textures.iter().any(|texture| texture.ui) && assets.textures.iter().any(|texture| !texture.ui));
    }

    /// Of the models' textures only the menu's are sampled clamped to their edge: the shop scrolls and rotates its textures
    /// past 0..1 and the scene's tile, which a clamp would smear. Of the end images only the gradation is, whose two edges
    /// must not blend into each other.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn only_the_menu_textures_and_the_credits_gradation_are_flagged_edge_clamped() {
        let catalog = catalog();
        let names: Vec<_> = catalog
            .autonomous_models()
            .iter()
            .chain(catalog.shop_models())
            .chain(catalog.ending_models())
            .chain(catalog.menu_models())
            .copied()
            .collect();
        let assets = SceneAssets::resolve(content(), catalog, &names).unwrap();
        for asset in &assets.assets {
            let menu = catalog.menu_models().contains(&asset.name.as_str());
            for &frame in asset.resources.iter().flat_map(|resource| &resource.frames) {
                assert_eq!(
                    assets.textures[frame].edge_clamped, menu,
                    "{}: {}",
                    asset.name, assets.textures[frame].name
                );
            }
        }
        assert!(assets.textures.iter().any(|texture| texture.edge_clamped));
        for name in ["END_CONGRATULATIONS", "END_GRADATION", "END_STAFF1", "END_STAFF2"] {
            let texture = assets.textures.iter().find(|texture| texture.name == name).expect("an end image");
            assert_eq!(texture.edge_clamped, name == "END_GRADATION", "{name}");
        }
    }

    /// The prepared scene of the static OSAKA pose, with the TV shop open when `shop`; `run` draws it. A scene borrows its
    /// assets and its producer, so it lives only inside this call.
    pub(crate) fn with_prepared_scene<R>(
        shop: bool,
        run: impl FnOnce(&SceneAssets, &mut openosaka_scene::scene::PreparedScene<'_, '_>) -> R,
    ) -> R {
        with_prepared_scene_of(shop, |_| {}, run)
    }

    /// [`with_prepared_scene`] over assets that `adjust` changed after they were read.
    pub(crate) fn with_prepared_scene_of<R>(
        shop: bool,
        adjust: impl FnOnce(&mut SceneAssets),
        run: impl FnOnce(&SceneAssets, &mut openosaka_scene::scene::PreparedScene<'_, '_>) -> R,
    ) -> R {
        with_staged_scene(catalog(), shop, adjust, |_| {}, run)
    }

    /// [`with_prepared_scene_of`] under the rules of `catalog`, with the scene that `stage` set up before its pass.
    fn with_staged_scene<R>(
        catalog: &Catalog<'_>,
        shop: bool,
        adjust: impl FnOnce(&mut SceneAssets),
        stage: impl FnOnce(&mut AutonomousScene<'_>),
        run: impl FnOnce(&SceneAssets, &mut openosaka_scene::scene::PreparedScene<'_, '_>) -> R,
    ) -> R {
        let names: Vec<_> = catalog.autonomous_models().iter().chain(catalog.shop_models()).copied().collect();
        let mut assets = SceneAssets::resolve(content(), catalog, &names).unwrap();
        adjust(&mut assets);
        let clips = ShopClips::load(content(), catalog).unwrap();
        let setup = SceneSetup::source();
        let mut scene = AutonomousScene::new_with_shop(catalog, &assets, &setup, &clips).unwrap();
        if shop {
            scene
                .set_shop(Some(ShopOverlay {
                    viewport: (640, 480),
                    tv_root: [1600.0, -1550.0],
                    balloon_root: [1600.0, -1550.0],
                    card: None,
                    price: 0,
                    display: CandidateDisplay::Card,
                    ending_offer: false,
                    dial_positions: [0.0; 8],
                    updates: 0,
                    spin: 0.0,
                    tv_query: 0.0,
                    animate_query: 0.0,
                }))
                .unwrap();
        }
        stage(&mut scene);
        let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
        scene
            .update(
                osaka.transforms.iter().map(|transform| {
                    openosaka_scene::scene::PoseWrite::written(transform.scalars, transform.attribute as i32 as f32)
                }),
                &[("osaka_face", 1.0)],
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                0.0,
                CameraInput::default(),
                &openosaka_scene::scene::model_source(osaka),
            )
            .unwrap();
        scene
            .advance_pass(
                16.666666,
                CameraProjection {
                    fov_factor: openosaka_scene::scene::FOV_FACTOR,
                    aspect: 4.0 / 3.0,
                    near: openosaka_scene::scene::NEAR_PLANE,
                    far: openosaka_scene::scene::FAR_PLANE,
                },
            )
            .unwrap();
        scene.finish_pass();
        let mut prepared = scene.prepare().unwrap();
        run(&assets, &mut prepared)
    }

    /// The balloon of a speech written out of words is composed when a frame first shows it, and drawn over the room
    /// with its white fill and dark words.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn a_written_speech_is_drawn_over_the_room() {
        let source = r#"data:extend { { type = "speech", name = "t:hi", lines = { "Merry Christmas!" } } }"#;
        let ruleset = Ruleset::with_mods(&[openosaka_content::ModRules {
            id: "t".to_owned(),
            files: vec![openosaka_content::RuleFile { name: "t/a.luau".to_owned(), source: source.to_owned() }],
            ..openosaka_content::ModRules::default()
        }])
        .unwrap();
        let catalog = Catalog::of(&ruleset);
        let capture = |speech: Option<&str>| {
            let say = |scene: &mut AutonomousScene<'_>| scene.set_speech(speech, (640, 480)).unwrap();
            with_staged_scene(
                &catalog,
                false,
                |_| {},
                say,
                |assets, scene| {
                    let (mut context, mut presenter) = crate::GpuContext::headless(
                        (640, 480),
                        openosaka_config::Backend::Vulkan,
                        crate::GpuProfile::Interactive,
                        &openosaka_config::Gpu::Auto,
                        crate::SceneQuality::LEVEL_ZERO,
                    )
                    .unwrap();
                    context.draw(&mut presenter, assets, scene, None).unwrap();
                    context.readback_rgba(&mut presenter).unwrap()
                },
            )
        };
        let (silent, said) = (capture(None), capture(Some("t:hi")));
        let (silent, said) = (silent.as_chunks::<4>().0, said.as_chunks::<4>().0);
        let drawn: Vec<_> =
            said.iter().zip(silent).filter(|(said, silent)| said != silent).map(|(said, _)| said).collect();
        let white = drawn.iter().filter(|pixel| pixel[..3].iter().all(|&channel| channel > 240)).count();
        let ink = drawn.iter().filter(|pixel| pixel[..3].iter().all(|&channel| channel < 70)).count();
        // The box of 16 letters is some 170 by 40 pixels, mostly white, with its outline and words in ink.
        assert!(white > 3_000 && ink > 500, "{white} white and {ink} ink pixels");
        assert!(drawn.len() < 20_000, "{} pixels changed: the balloon alone", drawn.len());
    }

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn moving_the_main_light_without_changing_the_revision_updates_room_shadows() {
        with_prepared_scene(false, |assets, scene| {
            let (mut context, mut presenter) = crate::GpuContext::headless(
                (320, 240),
                openosaka_config::Backend::Vulkan,
                crate::GpuProfile::Interactive,
                &openosaka_config::Gpu::Auto,
                crate::SceneQuality { room_shadows: true, ..crate::SceneQuality::LEVEL_ZERO },
            )
            .unwrap();
            assert_eq!(context.shadows_warning(), None);
            let mut capture = |frame: &_| {
                context.draw(&mut presenter, assets, frame, None).unwrap();
                context.readback_rgba(&mut presenter).unwrap()
            };
            let before = capture(scene);
            let light = &mut scene.lights.make_mut()[0];
            light.world_position[0] += 160.0;
            light.view_position[0] += 160.0;
            let same_revision = capture(scene);
            scene.revision += 1;
            assert!(same_revision != before, "the moved light changes the image");
            assert!(same_revision == capture(scene), "a new revision must not change the shadow of the same frame");
        });
    }

    /// The render bundle that retains the primary scene's draws draws the pixels of the direct loop: for the whole
    /// draw list and for a shorter one, and it is recorded on the second present of a shape list, kept after, and dropped
    /// when the shapes change.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn retained_draw_commands_draw_the_pixels_of_the_direct_loop() {
        with_prepared_scene(false, |assets, scene| {
            let (mut context, mut presenter) = crate::GpuContext::headless(
                (640, 480),
                openosaka_config::Backend::Vulkan,
                crate::GpuProfile::Interactive,
                &openosaka_config::Gpu::Auto,
                crate::SceneQuality::LEVEL_ZERO,
            )
            .unwrap();
            assert!(context.retain_draws, "a context retains the draws of the primary scene");
            let all = scene.draws.len();
            for kept in [all, all - 1] {
                scene.draws.make_mut().truncate(kept);
                context.retain_draws = false;
                context.draw(&mut presenter, assets, scene, None).unwrap();
                let direct = context.readback_rgba(&mut presenter).unwrap();
                context.retain_draws = true;
                for present in 0..4 {
                    scene.revision += 1;
                    context.draw(&mut presenter, assets, scene, None).unwrap();
                    let recorded = presenter.with_uniforms(|slots| slots.retained_bundle().is_some()).unwrap();
                    assert_eq!(recorded, present >= 1, "{kept} draws, present {present}");
                    let image = context.readback_rgba(&mut presenter).unwrap();
                    assert!(
                        image == direct,
                        "{kept} draws, present {present}: the retained commands drew other pixels"
                    );
                }
            }
        });
    }

    /// A frame whose bone palettes total more than one 16 KiB window (here 618 entries, 1854 rows; one window holds 341
    /// entries) draws the pixels of the same scene whose palettes fit one window: the draws
    /// that moved out of the first window rebind the palette at a dynamic offset, directly and in the retained bundle, and
    /// the frame buffer grows to cover the farthest window.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn a_palette_over_one_window_draws_the_pixels_of_a_palette_in_one() {
        with_prepared_scene(false, |assets, scene| {
            let (mut context, mut presenter) = crate::GpuContext::headless(
                (640, 480),
                openosaka_config::Backend::Vulkan,
                crate::GpuProfile::Interactive,
                &openosaka_config::Gpu::Auto,
                crate::SceneQuality::LEVEL_ZERO,
            )
            .unwrap();
            context.retain_draws = false;
            context.draw(&mut presenter, assets, scene, None).unwrap();
            let one_window = context.readback_rgba(&mut presenter).unwrap();
            let windows = presenter.with_uniforms(|slots| slots.bindings().windows.to_vec()).unwrap();
            assert!(windows.iter().all(|&window| window == 0), "the real scene fits one window");

            // Entries: the real palette, 400 filler entries no draw reads, the real palette again. Every second skinned
            // draw reads the copy, which lies beyond the first window.
            const FILLER: usize = 400;
            let real = scene.palette_rows.len();
            assert!(real > 0 && (real + FILLER + real) * 3 > 2 * crate::constants::PALETTE_BINDING_ROWS);
            let copy = scene.palette_rows.to_vec();
            scene.palette_rows.make_mut().extend(std::iter::repeat_n([[7.0; 4]; 3], FILLER));
            scene.palette_rows.make_mut().extend(copy);
            let mut moved = 0;
            for draw in scene.draws.make_mut().iter_mut().filter(|draw| !draw.palette_rows.is_empty()) {
                moved += 1;
                if moved % 2 == 0 {
                    draw.palette_rows = draw.palette_rows.start + real + FILLER..draw.palette_rows.end + real + FILLER;
                }
            }
            assert!(moved >= 2, "the scene has skinned draws");
            for retained in [false, true] {
                context.retain_draws = retained;
                for present in 0..3 {
                    scene.revision += 1;
                    context.draw(&mut presenter, assets, scene, None).unwrap();
                    let windows: std::collections::BTreeSet<_> = presenter
                        .with_uniforms(|slots| slots.bindings().windows.to_vec())
                        .unwrap()
                        .into_iter()
                        .collect();
                    assert!(windows.len() >= 2, "the draws use several windows: {windows:?}");
                    let image = context.readback_rgba(&mut presenter).unwrap();
                    assert!(
                        image == one_window,
                        "retained {retained}, present {present}: the windowed palette drew other pixels"
                    );
                }
            }
            // A rejected revision must not leave its palette windows associated with the preceding revision.
            let mut invalid = scene.clone();
            invalid.revision += 1;
            for draw in invalid.draws.make_mut() {
                draw.palette_rows = 0..0;
            }
            invalid.draws.make_mut()[0].light_index = invalid.lights.len();
            assert!(context.draw(&mut presenter, assets, &invalid, None).is_err());
            context.draw(&mut presenter, assets, scene, None).unwrap();
            assert_eq!(context.readback_rgba(&mut presenter).unwrap(), one_window);
        });
    }

    /// A retained bundle never outlives the generated vertex buffer it was recorded against: when the buffer the balloon
    /// and the ending mask share is recreated (here with another balloon tip, so a stale bundle would draw the old one),
    /// the next presents draw the pixels of the direct loop.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn a_recreated_generated_buffer_is_not_drawn_from_a_stale_bundle() {
        with_prepared_scene(true, |assets, scene| {
            let (mut context, mut presenter) = crate::GpuContext::headless(
                (640, 480),
                openosaka_config::Backend::Vulkan,
                crate::GpuProfile::Interactive,
                &openosaka_config::Gpu::Auto,
                crate::SceneQuality::LEVEL_ZERO,
            )
            .unwrap();
            context.retain_draws = true;
            for _ in 0..3 {
                scene.revision += 1;
                context.draw(&mut presenter, assets, scene, None).unwrap();
            }
            assert!(
                presenter.with_uniforms(|slots| slots.retained_bundle().is_some()).unwrap(),
                "the bundle is recorded"
            );
            let before = context.readback_rgba(&mut presenter).unwrap();

            let balloon =
                scene.draws.make_mut().iter_mut().find(|draw| draw.source_transform_name == "TvBalloon").unwrap();
            balloon.balloon_tip = Some([5600.0, 6950.0]);
            // Dropping the slot makes the next revision create the generated buffers again.
            context.primary.as_mut().unwrap().1.generated = None;
            scene.revision += 1;
            context.draw(&mut presenter, assets, scene, None).unwrap();
            assert!(
                presenter.with_uniforms(|slots| slots.retained_bundle().is_none()).unwrap(),
                "the bundle of the old buffer is dropped, not replayed"
            );
            let recreated = context.readback_rgba(&mut presenter).unwrap();
            for present in 0..3 {
                scene.revision += 1;
                context.draw(&mut presenter, assets, scene, None).unwrap();
                let image = context.readback_rgba(&mut presenter).unwrap();
                assert!(image == recreated, "present {present} after the recreation");
            }
            context.retain_draws = false;
            scene.revision += 1;
            context.draw(&mut presenter, assets, scene, None).unwrap();
            let direct = context.readback_rgba(&mut presenter).unwrap();
            assert!(recreated == direct, "the direct loop draws the same image");
            assert!(before != direct, "the new balloon tip is visible, so a stale bundle would be caught");
        });
    }

    pub(crate) fn headless(size: (u32, u32)) -> (crate::GpuContext, crate::Presenter) {
        crate::GpuContext::headless(
            size,
            openosaka_config::Backend::Auto,
            crate::GpuProfile::Interactive,
            &openosaka_config::Gpu::Auto,
            crate::SceneQuality::LEVEL_ZERO,
        )
        .unwrap()
    }

    pub(crate) fn digest(image: &[u8]) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};

        let mut hasher = DefaultHasher::new();
        image.hash(&mut hasher);
        hasher.finish()
    }
}
