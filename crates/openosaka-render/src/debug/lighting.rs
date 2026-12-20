use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::mpsc,
    time::{Duration, Instant},
};

use super::lighting_colour;
use crate::{
    GpuContext, GpuProfile, RenderError, SceneQuality,
    context::{block_on, with_error_scopes},
    shadow::{
        lighting::{COMMON_SHADER, MASK_FORMAT, MeshBuffers, vec4_bytes},
        lighting_cache::{Bake, Cache},
        lighting_geometry::Triangles,
        lighting_raster::Raster,
        lighting_spheres::spheres,
        lighting_world::World,
    },
};
use openosaka_config::{Backend, Gpu};
use openosaka_scene::scene::{PreparedScene, SceneAssets};

pub use super::lighting_colour::{HYBRID_COLUMNS, MaskError};

const POSITION_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
/// Rigid triangle index and barycentrics per pixel, read by the hybrid's surface texels.
const SURFACE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Uint;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The number of raster/world timings on the same prepared pose, including the first draw.
const REPEATS: usize = 7;
/// Radius in source room units; keeps softness short at points near the receiver.
const LIGHT_RADIUS: f32 = 16.0;
/// Shared hemisphere range: spans the supports of the chair without filling the room with ambient shadow.
const CONTACT_RANGE: f32 = 28.0;
const READ_DEADLINE: Duration = Duration::from_secs(30);

/// One frame, left to right: legacy, raster, world, the hybrid in each of [`HYBRID_COLUMNS`], and dense world.
pub struct LightingShot {
    /// Unlabelled horizontal RGBA8 strip of those columns, each the canvas width.
    pub rgba: Vec<u8>,
    /// GPU pass timings, excluding CPU preparation and uploads: positions, raster, world, the hybrid's per-frame
    /// lookup, its bake (empty on frames that reuse the baked nodes), and dense world.
    pub gpu_ms: Option<[Vec<f64>; 6]>,
    /// The legacy frame on the capture device, as waits from its submission until the GPU finished it.
    pub legacy: FrameCost,
    /// The same frame with the lamp lighting evaluated per pixel, as the new columns draw it.
    pub pixel_lit: FrameCost,
    /// Whether the first raster timing includes rebuilding the rigid shadow maps.
    pub raster_cache_rebuilt: bool,
    /// Whether the hybrid baked its nodes on this frame.
    pub hybrid_baked: bool,
    /// The hybrid's grid nodes, each baked for both sides of its triangle.
    pub hybrid_nodes: u32,
    /// The hybrid's spheres for this frame's deforming geometry.
    pub hybrid_spheres: u32,
    /// CPU milliseconds to collect the presented triangle stream.
    pub geometry_ms: f64,
    /// CPU milliseconds to prepare the world visibility hierarchy and its upload.
    pub hierarchy_ms: f64,
    /// CPU milliseconds to fit the hybrid's spheres to the deforming geometry.
    pub spheres_ms: f64,
    /// Number of rigid and deforming opaque triangles, respectively.
    pub triangles: [u32; 2],
    /// The main light's world position.
    pub light: [f32; 3],
    /// Raster shadow textures, world BVH buffers and the hybrid's baked nodes with their tables, respectively,
    /// excluding shared captures and driver allocation.
    pub representation_bytes: [u64; 3],
    /// Raster, world and hybrid errors versus the dense world estimate, respectively.
    pub errors: [MaskError; 3],
}

/// A renderer's GPU time for the captured frame. Its device has no timestamp queries, so each sample is the wall
/// time from the end of the draw's submission until the device is idle, with the device idle beforehand.
pub struct FrameCost {
    /// One wait per redraw; each redraw uploads the frame's per-frame data again, as a new frame would.
    pub frame_ms: Vec<f64>,
    /// The same wait after an empty submission: the latency every sample includes.
    pub empty_ms: Vec<f64>,
}

/// The geometry, pipelines and caches used only by offscreen lighting comparisons.
pub struct LightingLab {
    device: wgpu::Device,
    queue: wgpu::Queue,
    timestamps: bool,
    geometry_pipeline: wgpu::RenderPipeline,
    raster: Raster,
    world: World,
    cache: Cache,
    uniform: wgpu::Buffer,
    camera_uniform: wgpu::BindGroup,
    common_layout: wgpu::BindGroupLayout,
    /// Renderers on the same adapter for the new columns' per-pixel lighting exposures.
    renderers: [GpuContext; 2],
}

impl LightingLab {
    /// Opens a separate device on the capture adapter. Regular window and wallpaper devices do not get these limits.
    ///
    /// # Errors
    /// Returns an error on unsupported backends or if the adapter cannot build the experimental pipelines.
    pub fn new(context: &GpuContext) -> Result<Self, RenderError> {
        let (backends, backend) = match context.backend() {
            wgpu::Backend::Vulkan => (wgpu::Backends::VULKAN, Backend::Vulkan),
            wgpu::Backend::Dx12 => (wgpu::Backends::DX12, Backend::Dx12),
            _ => return Err(RenderError("lighting comparison requires Vulkan or Direct3D 12".into())),
        };
        let current = context.adapter.get_info();
        let renderer = || -> Result<GpuContext, RenderError> {
            let quality = SceneQuality { pixel_lighting: true, room_shadows: false, ..context.quality };
            let gpu = Gpu::Named(current.name.clone());
            let (renderer, _) = GpuContext::headless((1, 1), backend, GpuProfile::Interactive, &gpu, quality)?;
            let info = renderer.adapter.get_info();
            if info.device_pci_bus_id != current.device_pci_bus_id || info.device != current.device {
                return Err(RenderError("a lighting comparison renderer opened another adapter".into()));
            }
            Ok(renderer)
        };
        let renderers = [renderer()?, renderer()?];
        let mut matches = block_on(context.instance.enumerate_adapters(backends)).into_iter().filter(|candidate| {
            let info = candidate.get_info();
            info.name == current.name
                && info.vendor == current.vendor
                && info.device == current.device
                && (current.device_pci_bus_id.is_empty() || info.device_pci_bus_id == current.device_pci_bus_id)
        });
        let adapter = matches
            .next()
            .ok_or_else(|| RenderError("the capture adapter is not available for the lighting comparison".into()))?;
        if matches.next().is_some() {
            return Err(RenderError("cannot distinguish identical adapters for the lighting comparison".into()));
        }
        let timestamp_features = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let timestamps = adapter.features().contains(timestamp_features);
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("lighting comparison"),
            required_features: if timestamps { timestamp_features } else { wgpu::Features::empty() },
            ..Default::default()
        }))
        .map_err(|error| RenderError::context("opening the lighting comparison device", error))?;
        with_error_scopes(&device, "creating lighting comparison pipelines", || {
            let uniform = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 7 * 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let constants = wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            };
            let camera = device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[constants] });
            let common_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[
                    constants,
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Uint,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });
            let camera_uniform = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &camera,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
            });
            let geometry_pipeline = camera_pipeline(&device, &camera);
            let raster = Raster::new(&device, &common_layout);
            let world = World::new(&device, &common_layout);
            let cache = Cache::new(&device, &common_layout, world.layout(), raster.textures_layout());
            Ok(Self {
                queue,
                device: device.clone(),
                timestamps,
                geometry_pipeline,
                raster,
                world,
                cache,
                uniform,
                camera_uniform,
                common_layout,
                renderers,
            })
        })
    }

    /// Compares both visibility algorithms on one frozen world frame, retaining the native material colours.
    ///
    /// # Errors
    /// Refuses interface frames, incompatible sampling modes, invalid geometry, and failed GPU draws or readback.
    pub fn capture(
        &mut self,
        context: &mut GpuContext,
        size: (u32, u32),
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
    ) -> Result<LightingShot, RenderError> {
        if scene.overlay.is_some() || scene.interface_start().is_some() {
            return Err(RenderError("close the in-game interface before comparing world lighting".into()));
        }
        if context.samples() != 1 || context.quality.contact_shadows || context.quality.room_shadows {
            return Err(RenderError("lighting comparison requires antialiasing and room shadows off".into()));
        }
        let [width, height] = [size.0, size.1];
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 2_097_152 {
            return Err(RenderError("lighting comparison requires a nonempty canvas of at most 2 Mi pixels".into()));
        }
        let light = scene.lights.first().ok_or_else(|| RenderError("the world frame has no main light".into()))?;
        let [lx, ly, lz, _] = light.world_position;
        let start = Instant::now();
        let triangles = Triangles::extract(assets, scene)?;
        if triangles.rigid.is_empty() && triangles.moving.is_empty() {
            return Err(RenderError("the world frame has no opaque lighting geometry".into()));
        }
        let geometry_ms = start.elapsed().as_secs_f64() * 1000.0;
        let device = self.device.clone();
        let visibility = with_error_scopes(&device, "drawing lighting comparison", || {
            self.visibility(size, scene, &triangles, [lx, ly, lz])
        });
        let frame = match visibility {
            Ok(frame) => frame,
            Err(error) => {
                self.raster.invalidate();
                self.cache.invalidate();
                return Err(error);
            }
        };
        self.cache.commit();
        let [raster, world, hybrid, dense] = &frame.masks;
        let (rgba, errors, legacy, pixel_lit) = lighting_colour::compose(
            context,
            &mut self.renderers,
            size,
            assets,
            scene,
            [raster, world, hybrid, dense],
        )?;
        Ok(LightingShot {
            rgba,
            gpu_ms: frame.gpu_ms,
            legacy,
            pixel_lit,
            raster_cache_rebuilt: frame.raster_cache_rebuilt,
            hybrid_baked: frame.bake.now,
            hybrid_nodes: frame.bake.nodes,
            hybrid_spheres: frame.spheres,
            geometry_ms,
            hierarchy_ms: frame.hierarchy_ms,
            spheres_ms: frame.spheres_ms,
            triangles: frame.counts,
            light: [lx, ly, lz],
            representation_bytes: [self.raster.texture_bytes(), self.world.storage_bytes(), self.cache.bytes()],
            errors,
        })
    }

    fn visibility(
        &mut self,
        (width, height): (u32, u32),
        scene: &PreparedScene<'_, '_>,
        triangles: &Triangles,
        [lx, ly, lz]: [f32; 3],
    ) -> Result<VisibilityFrame, RenderError> {
        let mut key = DefaultHasher::new();
        for position in &triangles.rigid {
            position.map(f32::to_bits).hash(&mut key);
        }
        let mut queue = self.queue.clone();
        let mut mesh = MeshBuffers::new(&self.device);
        mesh.update(&self.device, &mut queue, triangles, key.finish(), true)?;
        let start = Instant::now();
        self.world.prepare(&self.device, &self.queue, triangles, mesh.rigid_key)?;
        let hierarchy_ms = start.elapsed().as_secs_f64() * 1000.0;
        let view = scene.camera.view;
        let inverse_translation =
            |row: usize| -view[row] * view[12] - view[row + 1] * view[13] - view[row + 2] * view[14];
        let eye = [inverse_translation(0), inverse_translation(4), inverse_translation(8), CONTACT_RANGE];
        let mut uniforms = [[0.0; 4]; 7];
        uniforms[..4].copy_from_slice(&scene.pv_rows);
        uniforms[4] = eye;
        uniforms[5] = [lx, ly, lz, LIGHT_RADIUS];
        uniforms[6] = [1.0, 1.0, 1.0 / width as f32, -1.0 / height as f32];
        self.queue.write_buffer(&self.uniform, 0, &vec4_bytes(&uniforms));
        let start = Instant::now();
        let occluders = spheres(&triangles.moving);
        let spheres_ms = start.elapsed().as_secs_f64() * 1000.0;
        let bake = self.cache.prepare(
            &self.device,
            &mut queue,
            &triangles.rigid,
            &mesh,
            uniforms[5],
            &occluders,
            false,
            false,
        )?;

        let extent = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let target = |format, usage| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let world =
            target(POSITION_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
        let surfaces =
            target(SURFACE_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
        let depth = target(DEPTH_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let world_view = world.create_view(&wgpu::TextureViewDescriptor::default());
        let surface_view = surfaces.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        let common = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.common_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&world_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&surface_view) },
            ],
        });
        let masks: [wgpu::Texture; MASKS] = std::array::from_fn(|_| {
            target(MASK_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC)
        });
        let targets = masks.each_ref().map(|mask| mask.create_view(&wgpu::TextureViewDescriptor::default()));
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let times = self.timestamps.then(|| Timestamps::new(&self.device));
        let stamp = |encoder: &mut wgpu::CommandEncoder, index| {
            if let Some(times) = &times {
                encoder.write_timestamp(&times.set, index);
            }
        };
        stamp(&mut encoder, 0);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(color(&world_view)), Some(color(&surface_view))],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.geometry_pipeline);
            pass.set_bind_group(0, Some(&self.camera_uniform), &[]);
            for (buffer, count, instance) in
                [(&mesh.rigid, mesh.rigid_vertices, 0), (&mesh.moving, mesh.moving_vertices, 1)]
            {
                if count != 0 {
                    pass.set_vertex_buffer(0, Some(buffer.slice(..)));
                    pass.draw(0..count, instance..instance + 1);
                }
            }
        }
        stamp(&mut encoder, 1);
        let mut raster_cache_rebuilt = false;
        for repeat in 0..REPEATS as u32 {
            let time = 2 + repeat * 4;
            stamp(&mut encoder, time);
            raster_cache_rebuilt |=
                self.raster.encode(&self.queue, &mut encoder, &mesh, [lx, ly, lz], &common, &targets[0]);
            stamp(&mut encoder, time + 1);
            stamp(&mut encoder, time + 2);
            self.world.encode(&mut encoder, &common, &targets[1], false);
            stamp(&mut encoder, time + 3);
        }
        // The hybrid bakes only when its rigid geometry or light changed, then reads the nodes on every frame.
        stamp(&mut encoder, Timestamps::BAKE);
        if bake.now {
            self.cache.encode_bake(&mut encoder, &common, self.world.group());
        }
        stamp(&mut encoder, Timestamps::BAKE + 1);
        // The lookup keeps no state, so it repeats like the other candidates.
        for repeat in 0..REPEATS as u32 {
            stamp(&mut encoder, Timestamps::HYBRID + 2 * repeat);
            self.cache.encode(
                &mut encoder,
                &mesh,
                &common,
                self.world.group(),
                self.raster.shadow_group(),
                &targets[2],
            );
            stamp(&mut encoder, Timestamps::HYBRID + 2 * repeat + 1);
        }
        let final_slot = Timestamps::COUNT - 2;
        stamp(&mut encoder, final_slot);
        self.world.encode(&mut encoder, &common, &targets[3], true);
        stamp(&mut encoder, final_slot + 1);
        if let Some(times) = &times {
            times.copy(&mut encoder);
        }
        let row_bytes = width * 4;
        let padded_row = row_bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let bytes_per_mask = u64::from(padded_row) * u64::from(height);
        let readback = readback_buffer(&self.device, bytes_per_mask * MASKS as u64);
        for (i, mask) in masks.iter().enumerate() {
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: mask,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: i as u64 * bytes_per_mask,
                        bytes_per_row: Some(padded_row),
                        rows_per_image: Some(height),
                    },
                },
                extent,
            );
        }
        self.queue.submit([encoder.finish()]);
        let masks = map(&self.device, &readback, |bytes| {
            std::array::from_fn(|i| {
                let n = bytes_per_mask as usize;
                let mut image = Vec::with_capacity((row_bytes * height) as usize);
                for row in bytes[i * n..(i + 1) * n].chunks_exact(padded_row as usize) {
                    image.extend_from_slice(&row[..row_bytes as usize]);
                }
                image
            })
        })?;
        let mut gpu_ms = times.as_ref().map(|times| times.read(&self.device, &self.queue)).transpose()?;
        if let Some(times) = &mut gpu_ms
            && !bake.now
        {
            times[4].clear();
        }
        Ok(VisibilityFrame {
            masks,
            gpu_ms,
            hierarchy_ms,
            spheres_ms,
            spheres: occluders.len() as u32,
            counts: [mesh.rigid_vertices / 3, mesh.moving_vertices / 3],
            raster_cache_rebuilt,
            bake,
        })
    }
}

/// Raster, world, hybrid, and dense world masks.
const MASKS: usize = 4;

struct VisibilityFrame {
    masks: [Vec<u8>; MASKS],
    gpu_ms: Option<[Vec<f64>; 6]>,
    hierarchy_ms: f64,
    spheres_ms: f64,
    spheres: u32,
    counts: [u32; 2],
    raster_cache_rebuilt: bool,
    bake: Bake,
}

fn camera_pipeline(device: &wgpu::Device, camera: &wgpu::BindGroupLayout) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(camera)],
        immediate_size: 0,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("lighting camera position"),
        source: wgpu::ShaderSource::Wgsl(COMMON_SHADER.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("world_in_camera"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: 16,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x4],
            })],
        },
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("write_world"),
            compilation_options: Default::default(),
            targets: &[Some(POSITION_FORMAT.into()), Some(SURFACE_FORMAT.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn color(view: &wgpu::TextureView) -> wgpu::RenderPassColorAttachment<'_> {
    wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
    }
}

fn readback_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    })
}

fn map<T>(device: &wgpu::Device, buffer: &wgpu::Buffer, process: impl FnOnce(&[u8]) -> T) -> Result<T, RenderError> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    device
        .poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(READ_DEADLINE) })
        .map_err(|error| RenderError::context("waiting for lighting comparison", error))?;
    receiver
        .recv_timeout(READ_DEADLINE)
        .map_err(|error| RenderError::context("waiting for lighting comparison transfer", error))?
        .map_err(|error| RenderError::context("mapping lighting comparison", error))?;
    let result =
        process(&slice.get_mapped_range().map_err(|error| RenderError::context("reading lighting comparison", error))?);
    buffer.unmap();
    Ok(result)
}

struct Timestamps {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
}

impl Timestamps {
    const HYBRID: u32 = 2 + 4 * REPEATS as u32;
    const BAKE: u32 = Self::HYBRID + 2 * REPEATS as u32;
    const COUNT: u32 = Self::BAKE + 4;
    const SIZE: u64 = Self::COUNT as u64 * 8;

    fn new(device: &wgpu::Device) -> Self {
        Self {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: None,
                ty: wgpu::QueryType::Timestamp,
                count: Self::COUNT,
            }),
            resolve: device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: Self::SIZE,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            readback: readback_buffer(device, Self::SIZE),
        }
    }

    fn copy(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.resolve_query_set(&self.set, 0..Self::COUNT, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, Self::SIZE);
    }

    fn read(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<[Vec<f64>; 6], RenderError> {
        let milliseconds = f64::from(queue.get_timestamp_period()) / 1_000_000.0;
        map(device, &self.readback, |data| {
            let words = data.as_chunks::<8>().0;
            let duration = |slot| {
                let begin = u64::from_ne_bytes(words[slot]);
                let end = u64::from_ne_bytes(words[slot + 1]);
                end.saturating_sub(begin) as f64 * milliseconds
            };
            [
                vec![duration(0)],
                (0..REPEATS).map(|i| duration(2 + i * 4)).collect(),
                (0..REPEATS).map(|i| duration(4 + i * 4)).collect(),
                (0..REPEATS).map(|i| duration(Self::HYBRID as usize + 2 * i)).collect(),
                vec![duration(Self::BAKE as usize)],
                vec![duration(Self::COUNT as usize - 2)],
            ]
        })
    }
}
