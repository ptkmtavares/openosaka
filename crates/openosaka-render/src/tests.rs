mod outputs;
mod scale;

use std::sync::{LazyLock, mpsc};

use openosaka_content::ContentStore;
use openosaka_scene::{
    camera::CameraInput,
    scene::{
        AUTONOMOUS_MODELS, AutonomousScene, CameraProjection, CandidateDisplay, SHOP_MODELS, SceneAssets, SceneSetup,
        ShaderFamily, ShopClips, ShopOverlay,
    },
};

use crate::{
    constants::{DRAW_BLOCK_BYTES, FRAME_BLOCK_BYTES, MAX_LIGHTS, write_draw_block, write_frame_constants},
    context::block_on,
    resources::{
        SceneResources, draw_buffers, prepare_generated_geometry, texture_level_count, upload_bc7_texture,
        upload_texture,
    },
};

/// The imported content (tier 2): the directory named by `OPENOSAKA_CONTENT`.
fn content() -> &'static ContentStore {
    static STORE: LazyLock<ContentStore> = LazyLock::new(|| {
        let dir = openosaka_testkit::content();
        ContentStore::open(&dir)
            .unwrap_or_else(|error| panic!("OPENOSAKA_CONTENT={} is not imported content: {error}", dir.display()))
    });
    &STORE
}

fn vertex_readback(device: &wgpu::Device, queue: &wgpu::Queue, bound: &wgpu::Buffer) -> Vec<u8> {
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("balloon bound-VB regression readback"),
        size: 60,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_buffer_to_buffer(bound, 0, &readback, 0, 60);
    queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    let (tx, rx) = mpsc::sync_channel(1);
    slice.map_async(wgpu::MapMode::Read, move |result| {
        tx.send(result).unwrap();
    });
    device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).unwrap();
    rx.recv().unwrap().unwrap();
    let bytes = slice.get_mapped_range().unwrap().to_vec();
    readback.unmap();
    bytes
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

        for (first_entry, light_index, x_scale) in [(0, 0, 1.0), (5, 1, 0.75), (27, 1, 1.0)] {
            draw.palette_rows = first_entry..first_entry + 1;
            draw.light_index = light_index;
            let mut storage = vec![0xa5; 256 + 4];
            let offset = (0..4)
                .find(|offset| !(storage.as_ptr() as usize + offset).is_multiple_of(std::mem::align_of::<f32>()))
                .unwrap();
            let slot = &mut storage[offset..offset + 256];
            write_draw_block(slot, frame, &draw, x_scale, 0).unwrap();
            let block = &storage[offset..offset + DRAW_BLOCK_BYTES as usize];
            let row = |index: usize| floats(&block[index * 16..index * 16 + 16]);
            let context = format!("palette {first_entry}, light {light_index}");
            for matrix_row in 0..4 {
                assert_eq!(row(matrix_row), vec![20.0 + matrix_row as f32; 4], "{context}: matrix row {matrix_row}");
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
            assert_eq!(row(10), [x_scale, 0.0, 0.0, 0.0], "{context}: clip-x factor");
            assert!(storage[..offset].iter().all(|byte| *byte == 0xa5));
            assert!(
                storage[offset + DRAW_BLOCK_BYTES as usize..].iter().all(|byte| *byte == 0xa5),
                "the rest of the slot"
            );
        }

        let origin = [0.125, -0.25, 0.0, 0.0];
        let mut constants = vec![0xa5; FRAME_BLOCK_BYTES as usize];
        write_frame_constants(&mut constants, frame, origin).unwrap();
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
        assert!(write_frame_constants(&mut constants, frame, origin).is_err(), "too many lights");
    });
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn same_size_generated_balloon_rewrites_the_bound_vertex_buffer() {
    let names: Vec<_> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).copied().collect();
    let assets = SceneAssets::resolve(content(), &names).unwrap();
    let clips = ShopClips::load(content()).unwrap();
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
    scene
        .set_shop(Some(ShopOverlay {
            viewport: (640, 480),
            tv_root: [1600.0, -1550.0],
            balloon_root: [1600.0, -1550.0],
            card: None,
            display: CandidateDisplay::Card,
            ending_offer: false,
            dial_positions: [0.0; 8],
            updates: 0,
            spin: 0.0,
            tv_query: 0.0,
            animate_query: 0.0,
        }))
        .unwrap();
    let osaka = &assets.assets.iter().find(|asset| asset.name == "OSAKA").unwrap().model;
    // The pose passed is the static HGM pose, so it is also the authoritative one.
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
                fov_factor: f32::from_bits(0x3989_421d),
                aspect: f32::from_bits(0x3faa_aaab),
                near: 100.0,
                far: 10000.0,
            },
        )
        .unwrap();
    scene.finish_pass();
    let mut frame = scene.prepare().unwrap();
    let draw = frame.draws.make_mut().iter_mut().find(|draw| draw.source_transform_name == "TvBalloon").unwrap();
    let source_bytes = draw.geometry.selected_vertices().to_vec();

    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(descriptor);
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: None,
        power_preference: wgpu::PowerPreference::LowPower,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .unwrap();
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
    let mut slot = None;
    let mut tip_words = None;
    prepare_generated_geometry(&device, &queue, draw, &mut slot, &mut tip_words).unwrap();
    // This is the same selection used immediately before RenderPass::set_vertex_buffer.
    let bound = draw_buffers(&slot, &[], draw).unwrap().vertex.clone();
    assert_eq!(vertex_readback(&device, &queue, &bound), source_bytes);
    for tip in [[7100.0, 6850.0], [6900.0, 6850.0], [5600.0, 6950.0]] {
        draw.balloon_tip = Some(tip);
        prepare_generated_geometry(&device, &queue, draw, &mut slot, &mut tip_words).unwrap();
        let mut scratch = [0u8; 60];
        let expected = draw.generated_vertex_bytes(&mut scratch).unwrap();
        assert_eq!(vertex_readback(&device, &queue, &bound), expected);
        assert_eq!(draw.geometry.selected_vertices(), source_bytes, "constructor/source stays immutable");
        assert_eq!(&expected[..40], &source_bytes[..40]);
        assert_eq!(&expected[48..], &source_bytes[48..]);
    }
}

#[test]
fn texture_level_count_follows_the_setting_and_the_available_chain() {
    assert_eq!(texture_level_count(5, false), 1);
    assert_eq!(texture_level_count(5, true), 5);
    assert_eq!(texture_level_count(1, true), 1);
    assert_eq!(texture_level_count(0, true), 1);
}

/// Level `level` of `texture` read back as tightly packed RGBA8.
fn level_readback(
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
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(extent.1) },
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

/// `mipmaps` on uploads every level of the content's chain (extent `max(1, w >> i)`); off keeps the single level 0.
#[test]
fn upload_texture_writes_the_whole_chain_only_when_mipmaps_are_enabled() {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(descriptor);
    // Like `GpuContext::headless`: the hardware adapter, else the software one (lavapipe on a hosted runner).
    let adapter = [false, true]
        .into_iter()
        .find_map(|software| {
            block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: None,
                power_preference: wgpu::PowerPreference::LowPower,
                force_fallback_adapter: software,
                apply_limit_buckets: false,
            }))
            .ok()
        })
        .expect("a Vulkan adapter, hardware or software");
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
    let limits = device.limits();
    let texture = openosaka_content::DecodedTexture {
        width: 4,
        height: 2,
        mips: vec![vec![10; 4 * 2 * 4], vec![20; 2 * 4], vec![30; 4]],
    };
    let on = upload_texture(&device, &queue, &limits, "chain", &texture, true).unwrap();
    assert_eq!(on.texture().mip_level_count(), 3);
    for (level, extent, fill) in [(0, (4, 2), 10), (1, (2, 1), 20), (2, (1, 1), 30)] {
        let bytes = level_readback(&device, &queue, on.texture(), level, extent);
        assert_eq!(bytes, vec![fill; (extent.0 * extent.1 * 4) as usize], "level {level}");
    }
    let off = upload_texture(&device, &queue, &limits, "level0", &texture, false).unwrap();
    assert_eq!(off.texture().mip_level_count(), 1);
    assert_eq!(level_readback(&device, &queue, off.texture(), 0, (4, 2)), vec![10; 4 * 2 * 4]);
    let wrong = openosaka_content::DecodedTexture { width: 4, height: 2, mips: vec![vec![0; 32], vec![0; 4]] };
    let error = upload_texture(&device, &queue, &limits, "wrong", &wrong, true).err().expect("level 1 size mismatch");
    assert!(error.to_string().contains("level 1"), "{error}");
    assert!(
        upload_texture(&device, &queue, &limits, "wrong-off", &wrong, false).is_ok(),
        "off never reads further levels"
    );
}

/// The blocks of `level` of a BC7 `texture` read back, `blocks` of them across and down, tightly packed.
fn bc7_level_readback(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    level: u32,
    blocks: (u32, u32),
) -> Vec<u8> {
    const BLOCK_BYTES: u32 = 16;
    const BLOCK_SIDE: u32 = 4;
    let row = (blocks.0 * BLOCK_BYTES).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("bc7 level readback"),
        size: u64::from(row * blocks.1),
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
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(blocks.1) },
        },
        wgpu::Extent3d { width: blocks.0 * BLOCK_SIDE, height: blocks.1 * BLOCK_SIDE, depth_or_array_layers: 1 },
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
    let packed =
        mapped.chunks(row as usize).flat_map(|line| &line[..(blocks.0 * BLOCK_BYTES) as usize]).copied().collect();
    drop(mapped);
    readback.unmap();
    packed
}

/// A BC7 chain is written as the blocks that cover each level: the 4x4, 2x2 and 1x1 ends of an 8x8 chain are one block
/// each, and a texture that is not a whole number of blocks is refused.
#[test]
#[ignore = "needs a Vulkan adapter that supports BC texture compression"]
fn upload_bc7_texture_writes_the_blocks_that_cover_each_level() {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(descriptor);
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: None,
        power_preference: wgpu::PowerPreference::LowPower,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .expect("a hardware Vulkan adapter");
    assert!(adapter.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC), "the adapter has no BC support");
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: wgpu::Features::TEXTURE_COMPRESSION_BC,
        ..Default::default()
    }))
    .unwrap();
    let limits = device.limits();
    let blocks =
        |first: u8, count: usize| -> Vec<u8> { (0..count * 16).map(|i| first.wrapping_add(i as u8)).collect() };
    let texture = openosaka_content::Bc7Texture {
        width: 8,
        height: 8,
        mips: vec![blocks(1, 4), blocks(50, 1), blocks(100, 1), blocks(150, 1)],
    };
    let on = upload_bc7_texture(&device, &queue, &limits, "chain", &texture, true).unwrap();
    assert_eq!(on.texture().mip_level_count(), 4);
    assert_eq!(on.texture().format(), wgpu::TextureFormat::Bc7RgbaUnorm);
    for (level, across, written) in
        [(0, 2, &texture.mips[0]), (1, 1, &texture.mips[1]), (2, 1, &texture.mips[2]), (3, 1, &texture.mips[3])]
    {
        let read =
            bc7_level_readback(&device, &queue, on.texture(), level, (across, written.len() as u32 / 16 / across));
        assert_eq!(&read, written, "level {level}");
    }
    let off = upload_bc7_texture(&device, &queue, &limits, "level0", &texture, false).unwrap();
    assert_eq!(off.texture().mip_level_count(), 1);

    let odd = openosaka_content::Bc7Texture { width: 6, height: 4, mips: vec![blocks(0, 2)] };
    let error = upload_bc7_texture(&device, &queue, &limits, "odd", &odd, false).err().expect("6 is not a block side");
    assert!(error.to_string().contains("whole number of blocks"), "{error}");
    let short = openosaka_content::Bc7Texture { width: 8, height: 8, mips: vec![blocks(0, 4), blocks(0, 2)] };
    let error = upload_bc7_texture(&device, &queue, &limits, "short", &short, true).err().expect("level 1 size");
    assert!(error.to_string().contains("level 1"), "{error}");
}

/// Shop/ending/menu images and the white mask image stay level 0 whatever `mipmaps` says; scene textures do not.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn ui_and_mask_textures_are_flagged_level_zero_and_scene_textures_are_not() {
    let names: Vec<_> =
        AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).chain(openosaka_scene::scene::ENDING_MODELS).copied().collect();
    let assets = SceneAssets::resolve(content(), &names).unwrap();
    let flagged = |name: &str| assets.textures.iter().find(|texture| texture.name == name).map(|texture| texture.ui);
    assert_eq!(flagged("WHITETEX"), Some(true));
    for asset in assets
        .assets
        .iter()
        .filter(|asset| SHOP_MODELS.iter().chain(openosaka_scene::scene::ENDING_MODELS).any(|name| *name == asset.name))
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

/// The prepared scene of the static OSAKA pose, with the TV shop open when `shop`; `run` draws it. A scene borrows its
/// assets and its producer, so it lives only inside this call.
fn with_prepared_scene<R>(
    shop: bool,
    run: impl FnOnce(&SceneAssets, &mut openosaka_scene::scene::PreparedScene<'_, '_>) -> R,
) -> R {
    let names: Vec<_> = AUTONOMOUS_MODELS.iter().chain(SHOP_MODELS).copied().collect();
    let assets = SceneAssets::resolve(content(), &names).unwrap();
    let clips = ShopClips::load(content()).unwrap();
    let setup = SceneSetup::source();
    let mut scene = AutonomousScene::new_with_shop(&assets, &setup, &clips).unwrap();
    if shop {
        scene
            .set_shop(Some(ShopOverlay {
                viewport: (640, 480),
                tv_root: [1600.0, -1550.0],
                balloon_root: [1600.0, -1550.0],
                card: None,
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
                fov_factor: f32::from_bits(0x3989_421d),
                aspect: f32::from_bits(0x3faa_aaab),
                near: 100.0,
                far: 10000.0,
            },
        )
        .unwrap();
    scene.finish_pass();
    let mut prepared = scene.prepare().unwrap();
    run(&assets, &mut prepared)
}

/// CPU cost of `GpuContext::draw` on an offscreen Vulkan presenter (printed, nothing asserted), the direct loop against
/// the retained draw commands in the same process: the same revision drawn again, and a fresh revision each time (as
/// every blended present). Batches of frames are timed and the fastest and the median are printed, which keeps a busy
/// machine out of the number. Run with `cargo test -p openosaka-render --release --offline draw_cost -- --ignored
/// --nocapture`.
#[test]
#[ignore = "bench: needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
fn draw_cost_is_reported() {
    use std::time::Instant;

    const BATCHES: usize = 25;
    const FRAMES: u32 = 200;
    // A play frame draws about 73 submeshes; the whole static pose queues 208 (nothing gated), 222 with the shop.
    for (shop, keep) in [(false, 73), (false, usize::MAX), (true, usize::MAX)] {
        with_prepared_scene(shop, |assets, scene| {
            scene.draws.make_mut().truncate(keep);
            let (mut context, mut presenter) = crate::GpuContext::headless(
                (1280, 1024),
                openosaka_config::Backend::Vulkan,
                crate::GpuProfile::Interactive,
                crate::TextureSampling::LEVEL_ZERO,
            )
            .unwrap();
            for retained in [false, true] {
                context.retain_draws = retained;
                for fresh in [false, true] {
                    let mut batches = Vec::with_capacity(BATCHES);
                    for batch in 0..BATCHES + 1 {
                        let mut inside = std::time::Duration::ZERO;
                        for _ in 0..FRAMES {
                            scene.revision += u64::from(fresh);
                            let call = Instant::now();
                            context.draw(&mut presenter, assets, scene, None).unwrap();
                            inside += call.elapsed();
                        }
                        context.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                        if batch > 0 {
                            batches.push(inside.as_secs_f64() * 1e6 / f64::from(FRAMES));
                        }
                    }
                    batches.sort_by(f64::total_cmp);
                    eprintln!(
                        "BENCH shop={shop} draws={} palette_rows={} retained={retained} fresh_revision={fresh}: draw() min {:.1} us/frame, median {:.1}",
                        scene.draws.len(),
                        scene.palette_rows.len(),
                        batches[0],
                        batches[BATCHES / 2],
                    );
                }
            }
        });
    }
}

/// The render bundle that retains the primary scene's draws (Vulkan) draws the pixels of the direct loop: for the whole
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
            crate::TextureSampling::LEVEL_ZERO,
        )
        .unwrap();
        assert!(context.retain_draws, "a Vulkan context retains the draws of the primary scene");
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
                assert!(image == direct, "{kept} draws, present {present}: the retained commands drew other pixels");
            }
        }
    });
}

/// Reports what the first draw with the in-game menu (the `overlay` of `GpuContext::draw`) costs beyond a plain draw:
/// its `SceneResources` are built then (texture decode, upload, pipelines). Run with `-- --ignored --nocapture`.
#[test]
#[ignore = "bench: needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
fn menu_overlay_first_open_cost_is_reported() {
    use openosaka_scene::scene::{MENU_MODELS, MenuScene, MenuView};
    use std::time::Instant;

    let menu_assets = SceneAssets::resolve(content(), MENU_MODELS).unwrap();
    let mut menu = MenuScene::new(&menu_assets).unwrap();
    let view = MenuView {
        viewport: (640, 480),
        resolution: 0,
        shape: 1,
        fix: false,
        topmost: false,
        camera: true,
        hirahira: true,
        sound: false,
        balance: 7940,
        progress: 16.67,
        hover: None,
        keyboard_focus: false,
        dialog: None,
        scale: openosaka_scene::scene::menu_source_scale((640, 480)),
    };
    let menu_scene = menu.prepare(&view).unwrap();
    with_prepared_scene(false, |assets, scene| {
        let (mut context, mut presenter) = crate::GpuContext::headless(
            (640, 480),
            openosaka_config::Backend::Vulkan,
            crate::GpuProfile::Interactive,
            crate::TextureSampling::LEVEL_ZERO,
        )
        .unwrap();
        let timed = |context: &mut crate::GpuContext, presenter: &mut crate::Presenter, overlay| {
            let start = Instant::now();
            context.draw(presenter, assets, scene, overlay).unwrap();
            context.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            start.elapsed()
        };
        let first_plain = timed(&mut context, &mut presenter, None);
        let plain = timed(&mut context, &mut presenter, None);
        let first_menu = timed(&mut context, &mut presenter, Some((&menu_assets, menu_scene)));
        let menu_again = timed(&mut context, &mut presenter, Some((&menu_assets, menu_scene)));
        eprintln!(
            "MENU first plain draw {first_plain:?}, plain {plain:?}, first draw with the menu {first_menu:?}, next with the menu {menu_again:?}, menu textures {}",
            menu_assets.textures.len()
        );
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
            crate::TextureSampling::LEVEL_ZERO,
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
                let windows: std::collections::BTreeSet<_> =
                    presenter.with_uniforms(|slots| slots.bindings().windows.to_vec()).unwrap().into_iter().collect();
                assert!(windows.len() >= 2, "the draws use several windows: {windows:?}");
                let image = context.readback_rgba(&mut presenter).unwrap();
                assert!(
                    image == one_window,
                    "retained {retained}, present {present}: the windowed palette drew other pixels"
                );
            }
        }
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
            crate::TextureSampling::LEVEL_ZERO,
        )
        .unwrap();
        context.retain_draws = true;
        for _ in 0..3 {
            scene.revision += 1;
            context.draw(&mut presenter, assets, scene, None).unwrap();
        }
        assert!(presenter.with_uniforms(|slots| slots.retained_bundle().is_some()).unwrap(), "the bundle is recorded");
        let before = context.readback_rgba(&mut presenter).unwrap();

        let balloon = scene.draws.make_mut().iter_mut().find(|draw| draw.source_transform_name == "TvBalloon").unwrap();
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

/// Bytes the allocator holds live: the staging buffers of texture writes that the GPU has not consumed yet, besides the
/// resources themselves.
fn live_bytes(device: &wgpu::Device) -> u64 {
    device.generate_allocator_report().expect("a Vulkan device reports its allocator").total_allocated_bytes
}

/// The first texture upload flushes the queue about every `UPLOAD_BATCH_BYTES`, so the host-visible staging copies it
/// holds when `SceneResources::new` returns are one batch, not the whole 22.5 MiB catalogue.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
fn the_first_texture_upload_does_not_stage_the_whole_catalogue() {
    with_prepared_scene(false, |assets, scene| {
        let (context, _presenter) = crate::GpuContext::headless(
            (640, 480),
            openosaka_config::Backend::Vulkan,
            crate::GpuProfile::Interactive,
            crate::TextureSampling::LEVEL_ZERO,
        )
        .unwrap();
        let resources = crate::resources::SceneResources::new(
            &context.device,
            &context.queue,
            context.depth_format,
            assets,
            scene,
            crate::TextureSampling::LEVEL_ZERO,
        )
        .unwrap();
        // The first draw submits what the upload left pending; what is staged is what that submission still holds.
        context.queue.submit(std::iter::empty());
        let unpolled = live_bytes(&context.device);
        context.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let staged = unpolled - live_bytes(&context.device);
        eprintln!("STAGING held when the upload returned: {:.2} MiB", staged as f64 / (1 << 20) as f64);
        let catalogue: usize = assets
            .textures
            .iter()
            .map(|texture| texture.image.decode(openosaka_content::TextureLevels::Base).unwrap().base_rgba().len())
            .sum();
        assert!(catalogue > 3 * crate::resources::UPLOAD_BATCH_BYTES, "the catalogue spans several batches");
        assert!(
            staged <= 2 * crate::resources::UPLOAD_BATCH_BYTES as u64,
            "{staged} bytes of {catalogue} were still staged after the upload"
        );
        drop(resources);
    });
}

/// A rebuilt context decodes the scene's encoded images again: the textures of a second context hold the pixels of
/// the first, and the scene itself holds no decoded pixels in between.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter"]
fn a_rebuilt_context_uploads_the_same_texture_pixels() {
    with_prepared_scene(false, |assets, scene| {
        let build = || {
            let (context, _presenter) = crate::GpuContext::headless(
                (640, 480),
                openosaka_config::Backend::Vulkan,
                crate::GpuProfile::Interactive,
                crate::TextureSampling::LEVEL_ZERO,
            )
            .unwrap();
            let resources = crate::resources::SceneResources::new(
                &context.device,
                &context.queue,
                context.depth_format,
                assets,
                scene,
                crate::TextureSampling::LEVEL_ZERO,
            )
            .unwrap();
            (context, resources)
        };
        let (first_context, first) = build();
        let first_pixels: Vec<Vec<u8>> = assets
            .textures
            .iter()
            .zip(&first.textures)
            .map(|(named, texture)| {
                level_readback(
                    &first_context.device,
                    &first_context.queue,
                    texture.texture(),
                    0,
                    (named.image.width, named.image.height),
                )
            })
            .collect();
        drop((first, first_context));
        let (second_context, second) = build();
        for ((named, texture), before) in assets.textures.iter().zip(&second.textures).zip(&first_pixels) {
            let extent = (named.image.width, named.image.height);
            let after = level_readback(&second_context.device, &second_context.queue, texture.texture(), 0, extent);
            assert!(&after == before, "{}: the rebuilt texture differs", named.name);
        }
    });
}

/// With compression on, a hardware adapter that supports BC gets the UASTC textures as BC7 and the rest as RGBA8, in a
/// fraction of the bytes; with it off every texture is RGBA8, the pixels the content decodes to.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a hardware Vulkan adapter that supports BC texture compression"]
fn compression_auto_uploads_the_uastc_textures_as_bc7_and_off_uploads_rgba8() {
    with_prepared_scene(false, |assets, scene| {
        let stats = |compression, mipmaps| {
            let sampling = crate::TextureSampling { mipmaps, compression };
            let (context, _presenter) = crate::GpuContext::headless(
                (640, 480),
                openosaka_config::Backend::Vulkan,
                crate::GpuProfile::Interactive,
                sampling,
            )
            .unwrap();
            assert_ne!(context.adapter_kind(), crate::AdapterKind::Software, "this test needs a hardware adapter");
            SceneResources::new(&context.device, &context.queue, context.depth_format, assets, scene, sampling)
                .unwrap()
                .texture_stats()
        };
        for mipmaps in [false, true] {
            let off = stats(openosaka_config::TextureCompression::Off, mipmaps);
            let auto = stats(openosaka_config::TextureCompression::Auto, mipmaps);
            eprintln!("mipmaps {mipmaps}: off {off:?}, auto {auto:?}");
            assert_eq!((off.textures, off.compressed), (assets.textures.len(), 0), "off is RGBA8 everywhere");
            assert_eq!(auto.textures, off.textures);
            let candidates = assets.textures.iter().filter(|texture| texture.image.can_transcode_bc7()).count();
            assert!(candidates > 0, "the scene has UASTC textures to compress: {candidates}");
            assert_eq!(auto.compressed, candidates, "every UASTC texture of whole blocks is BC7, no other one");
            assert!(auto.bytes < off.bytes, "BC7 is smaller: {} against {}", auto.bytes, off.bytes);
        }
    });
}
