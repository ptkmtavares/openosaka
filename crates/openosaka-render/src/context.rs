use std::{
    future::Future,
    pin::pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Wake, Waker},
    thread,
};

use openosaka_config::{Backend, DEFAULT_FRAME_LATENCY, Fit, Gpu, TextureCompression};
use wgpu::rwh::{HasDisplayHandle, HasWindowHandle};

use crate::{
    RenderError, SceneQuality,
    group::Groups,
    pipelines::{PresentKind, create_clamp_sampler, create_present_pipeline, present_bind_layout},
    presenter::{Presenter, SurfaceSetup},
    resources::SceneResources,
    shadow,
    smaa::SmaaLibrary,
};

/// What the device is optimised for. Only the adapter choice differs: both profiles ask the allocator for the same
/// small blocks (`MEMORY_BLOCK_BYTES`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuProfile {
    /// A window the user watches: high-performance adapter.
    Interactive,
    /// A background wallpaper: low-power adapter.
    Wallpaper,
}

impl GpuProfile {
    fn power_preference(self) -> wgpu::PowerPreference {
        match self {
            Self::Interactive => wgpu::PowerPreference::HighPerformance,
            Self::Wallpaper => wgpu::PowerPreference::LowPower,
        }
    }

    /// How `gpu` (`graphics.gpu`) picks the adapter of this profile.
    fn choice(self, gpu: &Gpu) -> Choice<'_> {
        match gpu {
            Gpu::Auto => Choice::Power(self.power_preference()),
            Gpu::HighPerformance => Choice::Power(wgpu::PowerPreference::HighPerformance),
            Gpu::LowPower => Choice::Power(wgpu::PowerPreference::LowPower),
            Gpu::Named(name) => Choice::Named(name),
        }
    }
}

/// How one attempt picks its adapter.
#[derive(Debug, Clone, Copy)]
enum Choice<'a> {
    /// The adapter the backend ranks first for the power preference.
    Power(wgpu::PowerPreference),
    /// The first adapter whose name contains this text ([`name_matches`]).
    Named(&'a str),
}

/// Whether `adapter_name` contains the already lowercased `wanted` text.
fn name_matches(adapter_name: &str, wanted: &str) -> bool {
    adapter_name.to_lowercase().contains(wanted)
}

/// What a run that found no adapter for a named choice does next: ask again with the profile's own preference and
/// tell the user why.
struct Fallback {
    choice: Choice<'static>,
    warning: String,
}

/// The fallback after `gpu` found no usable adapter for `reason`; `None` when `gpu` was not a name, whose failure
/// is final.
fn fallback(gpu: &Gpu, profile: GpuProfile, reason: &str) -> Option<Fallback> {
    let Gpu::Named(name) = gpu else { return None };
    Some(Fallback {
        choice: Choice::Power(profile.power_preference()),
        warning: format!(
            "graphics.gpu {name:?} found no usable adapter ({reason}); using auto (`openosaka doctor` lists the adapters)"
        ),
    })
}

/// What kind of adapter a [`GpuContext`] runs on. The cost of an integrated adapter is part of the CPU package's, and
/// a software adapter's is all CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterKind {
    /// A graphics card with its own memory and power budget.
    Discrete,
    /// The GPU of the CPU package (an Intel iGPU, an AMD APU): its power is inside the package's.
    Integrated,
    /// A software rasterizer (llvmpipe, lavapipe, WARP): the work runs on the CPU.
    Software,
    /// A virtual GPU or an adapter the driver does not classify.
    Other,
}

impl From<wgpu::DeviceType> for AdapterKind {
    fn from(device_type: wgpu::DeviceType) -> Self {
        match device_type {
            wgpu::DeviceType::DiscreteGpu => Self::Discrete,
            wgpu::DeviceType::IntegratedGpu => Self::Integrated,
            wgpu::DeviceType::Cpu => Self::Software,
            wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => Self::Other,
        }
    }
}

/// What a device's memory allocator holds: the textures, buffers and staging memory of the scene and the surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuMemory {
    /// Bytes handed out to resources.
    pub allocated_bytes: u64,
    /// Bytes the allocator holds from the driver, whether handed out or not.
    pub reserved_bytes: u64,
}

/// What the scene's textures occupy on the GPU, as the primary scene uploaded them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneTextures {
    /// Textures uploaded.
    pub textures: usize,
    /// How many of them are BC7 (the rest are RGBA8).
    pub compressed: usize,
    /// Bytes of texel data of every level uploaded.
    pub bytes: u64,
}

/// Whether the device is asked for BC texture compression: the setting allows it, the adapter supports it, and the
/// adapter is not a software rasterizer, whose textures already occupy system memory.
fn wants_bc(compression: TextureCompression, kind: AdapterKind, supported: wgpu::Features) -> bool {
    compression == TextureCompression::Auto
        && kind != AdapterKind::Software
        && supported.contains(wgpu::Features::TEXTURE_COMPRESSION_BC)
}

/// The sample counts above one that a scene target can have, highest first. Source: the levels of
/// `graphics.antialiasing` (`msaa2`, `msaa4`, `msaa8`).
const MULTISAMPLE_COUNTS: [u32; 3] = [8, 4, 2];

/// The one sample count above one that every device supports for the scene's colour and depth formats without the
/// adapter's own format features. Source: the WebGPU specification's guaranteed counts for `Rgba8Unorm` and the depth
/// formats (1 and 4), as wgpu's sample-count validation reports them.
const GUARANTEED_MULTISAMPLE_COUNT: u32 = 4;

/// The room shadow atlases use hardware depth comparisons on Vulkan and Direct3D 12, with a 16-bit depth map to draw
/// into and sample, and the occlusion volume is an 8-bit 3D texture to sample and write.
fn room_shadows_supported(
    backend: wgpu::Backend,
    downlevel: wgpu::DownlevelFlags,
    depth_map: &wgpu::TextureFormatFeatures,
    volume: &wgpu::TextureFormatFeatures,
) -> bool {
    let drawn_and_sampled = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    let sampled_and_written = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
    matches!(backend, wgpu::Backend::Vulkan | wgpu::Backend::Dx12)
        && downlevel.contains(wgpu::DownlevelFlags::COMPARISON_SAMPLERS)
        && depth_map.allowed_usages.contains(drawn_and_sampled)
        && volume.allowed_usages.contains(sampled_and_written)
        && volume.flags.contains(wgpu::TextureFormatFeatureFlags::FILTERABLE)
}

/// The effective sample count for `requested` samples per pixel, and the warning when it is lower: the highest of
/// [`MULTISAMPLE_COUNTS`] that does not exceed `requested` and that `supported` accepts, 1 when none does.
fn resolve_samples(requested: u8, supported: impl Fn(u32) -> bool) -> (u32, Option<String>) {
    let requested = u32::from(requested);
    let effective = MULTISAMPLE_COUNTS.into_iter().find(|&count| count <= requested && supported(count)).unwrap_or(1);
    let warning = (effective < requested).then(|| {
        let instead =
            if effective > 1 { format!("using {effective}") } else { "drawing without multisampling".to_owned() };
        format!("graphics.antialiasing asks for {requested} samples, which this adapter cannot give the scene target; {instead}")
    });
    (effective, warning)
}

/// Whether the scene's colour and depth targets can have `count` samples per pixel: the guaranteed count, or any count
/// when the device was created with the adapter's own format features (`adapter_specific`), and then only if the colour
/// format can be rendered to and resolved and both formats list the count.
fn supported_samples(
    count: u32,
    adapter_specific: bool,
    color: &wgpu::TextureFormatFeatures,
    depth: &wgpu::TextureFormatFeatures,
) -> bool {
    (count == GUARANTEED_MULTISAMPLE_COUNT || adapter_specific)
        && color.allowed_usages.contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
        && color.flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE)
        && color.flags.sample_count_supported(count)
        && depth.flags.sample_count_supported(count)
}

/// Uncaptured wgpu device errors, shared with every presenter of the device.
pub(crate) type ErrorSink = Arc<Mutex<Option<String>>>;

/// Drains errors reported by the device, including from a recovered poisoned sink.
pub(crate) fn take_error(errors: &ErrorSink) -> Option<String> {
    errors.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
}

/// One wgpu instance, adapter and device, with the scene resources (textures, geometry, pipelines) uploaded once for
/// every [`Presenter`] drawn through it.
pub struct GpuContext {
    pub(crate) instance: wgpu::Instance,
    pub(crate) adapter: wgpu::Adapter,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    backend: wgpu::Backend,
    device_name: String,
    /// Why `graphics.gpu` named an adapter this context does not run on; `None` when it was honoured.
    adapter_warning: Option<String>,
    adapter_kind: AdapterKind,
    pub(crate) depth_format: wgpu::TextureFormat,
    pub(crate) errors: ErrorSink,
    pub(crate) present_layout: wgpu::BindGroupLayout,
    /// Presentation shader shared by all surface formats and processing modes.
    present_shader: wgpu::ShaderModule,
    /// Stretches a scene target of another size over the content rectangle ([`PresentKind::Resample`]).
    pub(crate) present_sampler: wgpu::Sampler,
    /// The SMAA passes' shared resources, built when a presenter first asks for SMAA (see [`crate::smaa`]).
    pub(crate) smaa: Arc<SmaaLibrary>,
    /// The screen fade of the scene pass, made by the first frame that fades.
    pub(crate) fade: Option<wgpu::RenderPipeline>,
    /// Presentation pipelines per surface format and kind, created on first use.
    present_pipelines: Vec<(wgpu::TextureFormat, PresentKind, wgpu::RenderPipeline)>,
    /// Address of the `SceneAssets` the primary resources were built from.
    pub(crate) primary: Option<(usize, SceneResources)>,
    /// Overlay resources, rebuilt when the overlay's `producer_id` changes.
    pub(crate) overlay: Option<(u64, SceneResources)>,
    /// The scene targets presenters of this context share, by content rectangle (see [`crate::group`]).
    pub(crate) groups: Groups,
    /// The scene's texture and multisampling quality (mip chains, anisotropy, bias, compression, multisampling).
    pub(crate) quality: SceneQuality,
    /// The samples per pixel of the scene targets: the highest count the adapter supports that does not exceed
    /// `graphics.antialiasing`, 1 when none does.
    pub(crate) samples: u32,
    /// Why `samples` is below what `graphics.antialiasing` asked for; `None` when it was honoured.
    samples_warning: Option<String>,
    /// Why `graphics.room_shadows` is off on this adapter although the setting asked for it; `None` otherwise.
    shadows_warning: Option<String>,
    /// Whether the primary scene's draw commands are kept as a render bundle between presents (see
    /// [`crate::draws::RetainedDraws`]). Always on: the tests turn it off to compare a bundle's pixels with the direct
    /// encoding's.
    pub(crate) retain_draws: bool,
    /// The chunks of staging memory the frame's constants and cloth vertices are written through (see
    /// [`crate::uploads::Uploads`]).
    pub(crate) belt: wgpu::util::StagingBelt,
    upload_chunk_bytes: u64,
    /// The interface renderer of the in-game menu, built by the first paint and dropped by [`GpuContext::release_ui`].
    pub(crate) ui: Option<crate::ui::UiPass>,
    /// Times the passes of every frame; present only when `SceneQuality::time_passes` asked for it and the adapter
    /// has timestamp queries.
    pub(crate) pass_timer: Option<crate::timing::PassTimer>,
}

/// How a software rasterizer (a CPU adapter: lavapipe, llvmpipe, WARP) takes part in one [`Step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Software {
    /// The adapter the backend ranks first for the power preference: a software one only when it has no other.
    Allowed,
    /// A hardware adapter only: a software adapter fails the step, so a later backend gets its turn.
    Excluded,
    /// The software adapter only.
    Only,
}

/// One way to ask for an adapter: the wgpu backends the instance enables and the software policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Step {
    backends: wgpu::Backends,
    software: Software,
    /// What error messages call the step.
    label: &'static str,
}

impl Step {
    /// Whether `adapter` is one this step accepts.
    fn admits(self, adapter: &wgpu::Adapter) -> Result<(), String> {
        if self.software == Software::Excluded && adapter.get_info().device_type == wgpu::DeviceType::Cpu {
            return Err("only a software adapter exists".into());
        }
        Ok(())
    }
}

const VULKAN: Step = Step { backends: wgpu::Backends::VULKAN, software: Software::Allowed, label: "Vulkan" };
const GL: Step = Step { backends: wgpu::Backends::GL, software: Software::Allowed, label: "OpenGL" };
const DX12: Step = Step { backends: wgpu::Backends::DX12, software: Software::Allowed, label: "Direct3D 12" };
/// DXGI lists WARP (Windows' software adapter) like any other adapter, ranked last; the automatic order skips it
/// here so OpenGL gets its turn before the software one ([`WARP`]).
const DX12_HARDWARE: Step = Step { software: Software::Excluded, ..DX12 };
const WARP: Step =
    Step { backends: wgpu::Backends::DX12, software: Software::Only, label: "Direct3D 12 software (WARP)" };

/// The steps a preference expands to, in the order they are tried. The automatic order on Windows is Vulkan, Direct3D
/// 12 on a hardware adapter, OpenGL, then WARP: Vulkan is the backend validated most, Direct3D 12 covers machines
/// without a Vulkan driver, WARP machines without any GPU driver. `windows` says which operating system's order.
fn plan(selection: Backend, windows: bool) -> &'static [Step] {
    match (selection, windows) {
        (Backend::Auto, true) => &[VULKAN, DX12_HARDWARE, GL, WARP],
        (Backend::Auto, false) => &[VULKAN, GL],
        (Backend::Vulkan, _) => &[VULKAN],
        (Backend::Dx12, _) => &[DX12],
        (Backend::OpenGl, _) => &[GL],
    }
}

/// The instance options of one step, without a display handle. Direct3D 12 compiles its shaders with FXC, the compiler
/// of the system's `d3dcompiler_47.dll`: wgpu's automatic choice would also load a `dxcompiler.dll` found on the
/// search path (any version), and DXC needs `dxcompiler.dll` and `dxil.dll` shipped beside the executable.
/// Indirect calls are not validated: nothing draws or dispatches indirectly, and the pipeline wgpu builds for that check
/// loses the device as it is created on NVIDIA's OpenGL.
fn instance_descriptor(backends: wgpu::Backends) -> wgpu::InstanceDescriptor {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.flags.remove(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL);
    descriptor.backends = backends;
    descriptor.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
    descriptor
}

enum AttemptError {
    AdapterUnavailable(String),
    Fatal(RenderError),
}

/// Why a run over the steps of a plan found no context.
enum PlanError {
    /// Every step lacked a usable adapter; the text says why, step by step.
    Unavailable(String),
    /// A step found an adapter and failed to start on it.
    Fatal(RenderError),
}

impl PlanError {
    fn into_render(self) -> RenderError {
        match self {
            Self::Unavailable(reason) => RenderError(reason),
            Self::Fatal(error) => error,
        }
    }
}

/// The adapter `choice` names on `instance` for `step`. `surface` is the target it must present to, when there is
/// one; `force_fallback` asks a power preference for the software adapter only.
fn find_adapter(
    instance: &wgpu::Instance,
    step: Step,
    choice: Choice<'_>,
    surface: Option<&wgpu::Surface<'_>>,
    force_fallback: bool,
) -> Result<wgpu::Adapter, String> {
    match choice {
        Choice::Power(power_preference) => {
            let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference,
                compatible_surface: surface,
                force_fallback_adapter: force_fallback,
                apply_limit_buckets: false,
            }))
            .map_err(|error| error.to_string())?;
            step.admits(&adapter)?;
            Ok(adapter)
        }
        Choice::Named(wanted) => {
            let needle = wanted.to_lowercase();
            block_on(instance.enumerate_adapters(step.backends))
                .into_iter()
                .find(|adapter| {
                    let info = adapter.get_info();
                    let software = info.device_type == wgpu::DeviceType::Cpu;
                    name_matches(&info.name, &needle)
                        && step.admits(adapter).is_ok()
                        && (step.software != Software::Only || software)
                        && surface.is_none_or(|surface| adapter.is_surface_supported(surface))
                })
                .ok_or_else(|| format!("no adapter named {wanted:?}"))
        }
    }
}

/// One adapter that a wgpu backend can see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterSummary {
    /// The graphics interface that lists it: `Vulkan`, `Gl`, `Dx12`.
    pub backend: String,
    /// Its name: what a user writes in `graphics.gpu` (or a part of it).
    pub name: String,
    /// What kind of adapter it is.
    pub kind: AdapterKind,
}

/// Every adapter the wgpu backends of `selection` can see, in the order the automatic plan lists them, each backend
/// and name once.
pub fn adapters(selection: Backend) -> Vec<AdapterSummary> {
    let mut found: Vec<AdapterSummary> = Vec::new();
    for step in plan(selection, cfg!(windows)) {
        let instance = wgpu::Instance::new(instance_descriptor(step.backends));
        for adapter in block_on(instance.enumerate_adapters(step.backends)) {
            let info = adapter.get_info();
            let summary = AdapterSummary {
                backend: format!("{:?}", info.backend),
                name: info.name,
                kind: AdapterKind::from(info.device_type),
            };
            if !found.contains(&summary) {
                found.push(summary);
            }
        }
    }
    found
}

/// One line per adapter, `Backend: name (kind)`, in the order of [`adapters`].
pub fn adapter_listing(selection: Backend) -> Vec<String> {
    adapters(selection)
        .into_iter()
        .map(|adapter| format!("{}: {} ({:?})", adapter.backend, adapter.name, adapter.kind))
        .collect()
}

struct Attempt {
    context: GpuContext,
    surface: wgpu::Surface<'static>,
    setup: SurfaceSetup,
}

impl GpuContext {
    /// `window` and `display` are any native presentation target (a winit window, a Wayland layer
    /// surface, a Win32 child window): only their raw handles are used. `surface` is the physical
    /// extent; `canvas` the virtual original canvas whose aspect the centered scene target keeps
    /// (see [`crate::present_rect`]). Pass equal extents for the strict 1:1 path. `gpu` is `graphics.gpu`: a named
    /// adapter that is not found, or cannot present to the target, falls back to `profile`'s own preference and
    /// leaves the reason in [`GpuContext::adapter_warning`]. Returns the context and the presenter of that first
    /// target; further targets join with [`GpuContext::attach`].
    #[expect(clippy::too_many_arguments, reason = "flat parameter list kept on purpose")]
    pub fn new<W, D>(
        window: Arc<W>,
        display: D,
        surface: (u32, u32),
        canvas: (u32, u32),
        fit: Fit,
        backend: Backend,
        profile: GpuProfile,
        gpu: &Gpu,
        quality: SceneQuality,
    ) -> Result<(Self, Presenter), RenderError>
    where
        W: HasWindowHandle + HasDisplayHandle + Send + Sync + 'static,
        D: HasDisplayHandle + std::fmt::Debug + Clone + Send + Sync + 'static,
    {
        Self::create(window, display, surface, canvas, fit, backend, profile, gpu, quality, false)
    }

    /// [`GpuContext::new`]; `transparent` asks for an alpha-compositing surface (the startup splash).
    #[expect(clippy::too_many_arguments, reason = "flat parameter list kept on purpose")]
    pub(crate) fn create<W, D>(
        window: Arc<W>,
        display: D,
        surface: (u32, u32),
        canvas: (u32, u32),
        fit: Fit,
        selection: Backend,
        profile: GpuProfile,
        gpu: &Gpu,
        quality: SceneQuality,
        transparent: bool,
    ) -> Result<(Self, Presenter), RenderError>
    where
        W: HasWindowHandle + HasDisplayHandle + Send + Sync + 'static,
        D: HasDisplayHandle + std::fmt::Debug + Clone + Send + Sync + 'static,
    {
        tracing::debug!(target: "openosaka::graphics", event = "graphics.requested", backend = ?selection, gpu = match gpu { Gpu::Auto => "auto", Gpu::HighPerformance => "high_performance", Gpu::LowPower => "low_power", Gpu::Named(_) => "named" }, profile = ?profile, headless = false, "Graphics backend requested");
        let run = |choice| Self::run_plan(&window, &display, selection, choice, transparent, quality);
        let mut warning = None;
        let mut attempt = match run(profile.choice(gpu)) {
            Ok(attempt) => attempt,
            Err(PlanError::Unavailable(reason)) => {
                let Some(fallback) = fallback(gpu, profile, &reason) else {
                    return Err(RenderError(reason));
                };
                tracing::debug!(target: "openosaka::graphics", event = "graphics.gpu_fallback", "Named GPU unavailable; trying the profile preference");
                warning = Some(fallback.warning);
                run(fallback.choice).map_err(PlanError::into_render)?
            }
            Err(PlanError::Fatal(error)) => return Err(error),
        };
        attempt.context.adapter_warning = warning;
        let mut presenter = Presenter::new(&attempt.context, attempt.surface, attempt.setup, canvas, fit);
        presenter.resize(surface.0, surface.1)?;
        Ok((attempt.context, presenter))
    }

    /// The first step of `plan(selection)` that opens a context on `choice`.
    fn run_plan<W, D>(
        window: &Arc<W>,
        display: &D,
        selection: Backend,
        choice: Choice<'_>,
        transparent: bool,
        quality: SceneQuality,
    ) -> Result<Attempt, PlanError>
    where
        W: HasWindowHandle + HasDisplayHandle + Send + Sync + 'static,
        D: HasDisplayHandle + std::fmt::Debug + Clone + Send + Sync + 'static,
    {
        let mut failures = Vec::new();
        for step in plan(selection, cfg!(windows)) {
            match Self::try_step(window, display.clone(), *step, transparent, choice, quality) {
                Ok(attempt) => return Ok(attempt),
                Err(AttemptError::AdapterUnavailable(error)) => {
                    tracing::debug!(target: "openosaka::graphics", event = "graphics.backend_unavailable", backend = step.label, headless = false, detail = %error, "Graphics backend unavailable");
                    failures.push(format!("no presentation-capable {} adapter ({error})", step.label));
                }
                Err(AttemptError::Fatal(error)) if failures.is_empty() => {
                    tracing::debug!(target: "openosaka::graphics", event = "graphics.backend_failed", backend = step.label, headless = false, detail = %error, "Graphics backend initialization failed");
                    return Err(PlanError::Fatal(error));
                }
                Err(AttemptError::Fatal(error)) => {
                    tracing::debug!(target: "openosaka::graphics", event = "graphics.backend_failed", backend = step.label, headless = false, detail = %error, "Graphics backend initialization failed");
                    return Err(PlanError::Fatal(RenderError(format!(
                        "{}; {} initialization failed: {error}",
                        failures.join("; "),
                        step.label
                    ))));
                }
            }
        }
        Err(PlanError::Unavailable(failures.join("; ")))
    }

    fn try_step<W, D>(
        window: &Arc<W>,
        display: D,
        step: Step,
        transparent: bool,
        choice: Choice<'_>,
        quality: SceneQuality,
    ) -> Result<Attempt, AttemptError>
    where
        W: HasWindowHandle + HasDisplayHandle + Send + Sync + 'static,
        D: HasDisplayHandle + std::fmt::Debug + Clone + Send + Sync + 'static,
    {
        let backends = step.backends;
        window
            .window_handle()
            .map_err(|error| AttemptError::Fatal(RenderError::context("querying native window handle", error)))?;
        display
            .display_handle()
            .map_err(|error| AttemptError::Fatal(RenderError::context("querying native display handle", error)))?;
        let instance = wgpu::Instance::new(instance_descriptor(backends).with_display_handle(Box::new(display)));
        let surface = match instance.create_surface(Arc::clone(window)) {
            Ok(surface) => surface,
            Err(error) => {
                // A live target can lack a presentation backend before adapter selection (e.g. no Vulkan ICD).
                return Err(AttemptError::AdapterUnavailable(format!(
                    "creating native surface for {backends:?}: {error}"
                )));
            }
        };
        let adapter = find_adapter(&instance, step, choice, Some(&surface), step.software == Software::Only)
            .map_err(AttemptError::AdapterUnavailable)?;

        let setup = surface_setup(&adapter, &surface, transparent).map_err(AttemptError::Fatal)?;
        let context = Self::from_adapter(instance, adapter, quality).map_err(AttemptError::Fatal)?;
        Ok(Attempt { context, surface, setup })
    }

    /// A context with no window or surface, for rendering to memory (`Presenter::offscreen`): the first step of
    /// `plan` whose adapter exists, falling back to a software adapter when no hardware one does. `size` is the
    /// canvas and the image size. `gpu` falls back as in [`GpuContext::new`].
    pub fn headless(
        size: (u32, u32),
        selection: Backend,
        profile: GpuProfile,
        gpu: &Gpu,
        quality: SceneQuality,
    ) -> Result<(Self, Presenter), RenderError> {
        tracing::debug!(target: "openosaka::graphics", event = "graphics.requested", backend = ?selection, gpu = match gpu { Gpu::Auto => "auto", Gpu::HighPerformance => "high_performance", Gpu::LowPower => "low_power", Gpu::Named(_) => "named" }, profile = ?profile, headless = true, "Graphics backend requested");
        let mut warning = None;
        let mut context = match Self::headless_context(selection, profile.choice(gpu), quality) {
            Ok(context) => context,
            Err(PlanError::Unavailable(reason)) => match fallback(gpu, profile, &reason) {
                Some(fallback) => {
                    tracing::debug!(target: "openosaka::graphics", event = "graphics.gpu_fallback", "Named GPU unavailable; trying the profile preference");
                    warning = Some(fallback.warning);
                    Self::headless_context(selection, fallback.choice, quality).map_err(|error| match error {
                        PlanError::Unavailable(reason) => {
                            RenderError(format!("no adapter for offscreen rendering ({reason})"))
                        }
                        PlanError::Fatal(error) => error,
                    })?
                }
                None => return Err(RenderError(format!("no adapter for offscreen rendering ({reason})"))),
            },
            Err(PlanError::Fatal(error)) => return Err(error),
        };
        context.adapter_warning = warning;
        let presenter = Presenter::offscreen(&context, size)?;
        Ok((context, presenter))
    }

    /// The first step of `plan(selection)` with an adapter for `choice`, hardware before software.
    fn headless_context(selection: Backend, choice: Choice<'_>, quality: SceneQuality) -> Result<Self, PlanError> {
        let mut failures = Vec::new();
        for step in plan(selection, cfg!(windows)) {
            let instance = wgpu::Instance::new(instance_descriptor(step.backends));
            let passes: &[bool] = match step.software {
                Software::Allowed if matches!(choice, Choice::Named(_)) => &[false],
                Software::Allowed => &[false, true],
                Software::Excluded => &[false],
                Software::Only => &[true],
            };
            let adapter = passes.iter().find_map(|&software| {
                find_adapter(&instance, *step, choice, None, software)
                    .map_err(|error| {
                        tracing::debug!(target: "openosaka::graphics", event = "graphics.backend_unavailable", backend = step.label, headless = true, software, detail = %error, "Graphics adapter unavailable");
                        // The hardware and software passes of one step often fail with the same words.
                        let failure = format!("{}: {error}", step.label);
                        if !failures.contains(&failure) {
                            failures.push(failure);
                        }
                    })
                    .ok()
            });
            if let Some(adapter) = adapter {
                return Self::from_adapter(instance, adapter, quality).map_err(PlanError::Fatal);
            }
        }
        Err(PlanError::Unavailable(failures.join("; ")))
    }

    /// The device, queue and shared state of `adapter`, with the shared fallback baseline limits.
    fn from_adapter(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        mut quality: SceneQuality,
    ) -> Result<Self, RenderError> {
        let depth_format = [wgpu::TextureFormat::Depth24PlusStencil8, wgpu::TextureFormat::Depth24Plus]
            .into_iter()
            .find(|format| {
                adapter
                    .get_texture_format_features(*format)
                    .allowed_usages
                    .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
            })
            .ok_or_else(|| {
                RenderError("adapter supports neither shared 24-bit depth render-attachment format".into())
            })?;
        // Only 1 and 4 samples are guaranteed for the scene's formats; the other counts need the device to be created
        // with the adapter's own format features, which is asked for only when the setting wants multisampling.
        let format_features = wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
        let adapter_specific = quality.antialiasing.samples() > 1 && adapter.features().contains(format_features);
        let color_features = adapter.get_texture_format_features(wgpu::TextureFormat::Rgba8Unorm);
        let depth_features = adapter.get_texture_format_features(depth_format);
        let (samples, samples_warning) = resolve_samples(quality.antialiasing.samples(), |count| {
            supported_samples(count, adapter_specific, &color_features, &depth_features)
        });
        if samples_warning.is_some() {
            tracing::debug!(target: "openosaka::graphics", event = "graphics.samples_degraded", requested = quality.antialiasing.samples(), selected = samples, "Multisampling reduced");
        }

        let adapter_info = adapter.get_info();
        let shadows_warning = (quality.room_shadows
            && !room_shadows_supported(
                adapter_info.backend,
                adapter.get_downlevel_capabilities().flags,
                &adapter.get_texture_format_features(shadow::DEPTH_MAP_FORMAT),
                &adapter.get_texture_format_features(shadow::OCCLUSION_FORMAT),
            ))
        .then(|| {
            quality.room_shadows = false;
            format!(
                "graphics.room_shadows needs Vulkan or Direct3D 12 with depth comparison sampling, which {} on {:?} does not give; the room is drawn without it",
                adapter_info.name, adapter_info.backend
            )
        });
        let bc = wants_bc(quality.compression, AdapterKind::from(adapter_info.device_type), adapter.features());
        let timestamps = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let timed = quality.time_passes && adapter.features().contains(timestamps);
        let mut required_features = wgpu::Features::empty();
        required_features.set(timestamps, timed);
        required_features.set(wgpu::Features::TEXTURE_COMPRESSION_BC, bc);
        required_features.set(format_features, adapter_specific);
        let limits = wgpu::Limits::downlevel_webgl2_defaults();
        let descriptor = wgpu::DeviceDescriptor {
            label: Some("osaka shared renderer"),
            required_features,
            required_limits: limits.using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::Manual {
                suballocated_device_memory_block_size: MEMORY_BLOCK_BYTES..MEMORY_BLOCK_BYTES,
            },
            ..Default::default()
        };
        let (device, queue) = block_on(adapter.request_device(&descriptor)).map_err(|error| {
            tracing::debug!(target: "openosaka::graphics", event = "graphics.device_failed", backend = ?adapter_info.backend, detail = %error, "Graphics device initialization failed");
            RenderError::context(format!("requesting {:?} device {}", adapter_info.backend, adapter_info.name), error)
        })?;
        tracing::info!(target: "openosaka::graphics", event = "graphics.selected", backend = ?adapter_info.backend, adapter_kind = ?AdapterKind::from(adapter_info.device_type), "Graphics backend selected");
        let errors: ErrorSink = Arc::new(Mutex::new(None));
        let error_sink = Arc::clone(&errors);
        device.on_uncaptured_error(Arc::new(move |error| {
            let mut slot = error_sink.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let message = error.to_string();
            if let Some(previous) = slot.as_mut() {
                previous.push_str("; ");
                previous.push_str(&message);
            } else {
                *slot = Some(message);
            }
        }));
        let present_layout = present_bind_layout(&device);
        let present_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("present pass (copy, resample, process)"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/present.wgsl").into()),
        });
        let present_sampler = create_clamp_sampler(&device);
        let smaa = SmaaLibrary::new(&device, &queue, &present_layout, &present_sampler);
        let belt = wgpu::util::StagingBelt::new(device.clone(), BELT_CHUNK_BYTES);
        let pass_timer = timed.then(|| crate::timing::PassTimer::new(&device, queue.get_timestamp_period()));
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            backend: adapter_info.backend,
            device_name: adapter_info.name,
            depth_format,
            errors,
            present_layout,
            present_shader,
            present_sampler,
            smaa,
            fade: None,
            present_pipelines: Vec::new(),
            primary: None,
            overlay: None,
            groups: Groups::new(samples),
            quality,
            retain_draws: true,
            belt,
            upload_chunk_bytes: BELT_CHUNK_BYTES,
            ui: None,
            pass_timer,
            adapter_kind: AdapterKind::from(adapter_info.device_type),
            adapter_warning: None,
            samples,
            samples_warning,
            shadows_warning,
        })
    }

    /// Adds a presentation target to this context's device. `Ok(None)`: this context's adapter cannot present to
    /// the surface; the caller creates another context.
    pub fn attach<W>(
        &self,
        window: Arc<W>,
        surface: (u32, u32),
        canvas: (u32, u32),
        fit: Fit,
    ) -> Result<Option<Presenter>, RenderError>
    where
        W: HasWindowHandle + HasDisplayHandle + Send + Sync + 'static,
    {
        let native = self
            .instance
            .create_surface(window)
            .map_err(|error| RenderError::context("creating native surface", error))?;
        if !self.adapter.is_surface_supported(&native) {
            return Ok(None);
        }
        let setup = surface_setup(&self.adapter, &native, false)?;
        let mut presenter = Presenter::new(self, native, setup, canvas, fit);
        presenter.resize(surface.0, surface.1)?;
        Ok(Some(presenter))
    }

    /// The graphics backend the device was created on.
    pub fn backend(&self) -> wgpu::Backend {
        self.backend
    }

    /// The adapter's name as the driver reports it.
    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// What kind of adapter the device runs on, as the driver reports it.
    pub fn adapter_kind(&self) -> AdapterKind {
        self.adapter_kind
    }

    /// The warning to show when `graphics.gpu` named an adapter that was not found, or could not present to the
    /// target, and the context runs on the profile's own choice instead; `None` otherwise.
    pub fn adapter_warning(&self) -> Option<&str> {
        self.adapter_warning.as_deref()
    }

    /// The samples per pixel the scene targets are drawn with: the count `graphics.antialiasing` asks for, or the
    /// highest below it that the adapter supports (1: no multisampling).
    pub fn samples(&self) -> u32 {
        self.samples
    }

    /// The warning to show when the adapter cannot give the scene target the samples `graphics.antialiasing` asks for
    /// and the context runs on [`GpuContext::samples`] instead; `None` otherwise.
    pub fn samples_warning(&self) -> Option<&str> {
        self.samples_warning.as_deref()
    }

    /// Grows staging chunks for a shadowed frame before its first write. Each chunk remaps independently after
    /// submit, so keep the constants and cloth in one chunk whenever the device's buffer limit permits it.
    pub(crate) fn reserve_shadow_uploads(&mut self, bytes: u64) {
        if bytes > self.upload_chunk_bytes {
            let capacity = bytes.checked_next_power_of_two().unwrap_or(bytes).min(self.device.limits().max_buffer_size);
            if capacity > self.upload_chunk_bytes {
                self.belt = wgpu::util::StagingBelt::new(self.device.clone(), capacity);
                self.upload_chunk_bytes = capacity;
            }
        }
    }

    /// The warning to show when `graphics.room_shadows` asked for room shadows this adapter cannot draw and the context
    /// draws the room without them; `None` otherwise.
    pub fn shadows_warning(&self) -> Option<&str> {
        self.shadows_warning.as_deref()
    }

    /// Every warning the context has for its frontend to show, one per line: [`GpuContext::adapter_warning`],
    /// [`GpuContext::samples_warning`], then [`GpuContext::shadows_warning`].
    pub fn warnings(&self) -> impl Iterator<Item = &str> {
        self.adapter_warning().into_iter().chain(self.samples_warning()).chain(self.shadows_warning())
    }

    /// The warnings about mods' shaders the GPU refused since the last call, one per shader and role. A frontend shows
    /// them after a draw; the game draws on with its own shading.
    pub fn take_effect_warnings(&mut self) -> Vec<String> {
        self.primary.as_mut().map_or_else(Vec::new, |(_, resources)| std::mem::take(&mut resources.effects.warnings))
    }

    /// What the device's allocator holds now; `None` on a backend that does not report it (Vulkan and Direct3D 12 do).
    pub fn memory(&self) -> Option<GpuMemory> {
        let report = self.device.generate_allocator_report()?;
        Some(GpuMemory { allocated_bytes: report.total_allocated_bytes, reserved_bytes: report.total_reserved_bytes })
    }

    /// How long the GPU spent on each part of the last frame that drew the scene, when the context was made with
    /// `SceneQuality::time_passes` on an adapter with timestamp queries; `None` otherwise.
    pub fn last_pass_times(&self) -> Option<crate::timing::PassTimes> {
        self.pass_timer.as_ref().and_then(crate::timing::PassTimer::last)
    }

    /// What the primary scene's textures occupy on the GPU; `None` before the first draw built them.
    pub fn scene_textures(&self) -> Option<SceneTextures> {
        self.primary.as_ref().map(|(_, resources)| resources.texture_stats())
    }

    pub(crate) fn take_uncaptured_error(&self) -> Option<String> {
        take_error(&self.errors)
    }

    /// The presentation pipeline of `kind` for `format`, created on first use.
    pub(crate) fn present_pipeline(&mut self, format: wgpu::TextureFormat, kind: PresentKind) -> wgpu::RenderPipeline {
        if let Some((_, _, pipeline)) =
            self.present_pipelines.iter().find(|(known, known_kind, _)| *known == format && *known_kind == kind)
        {
            return pipeline.clone();
        }
        let pipeline = create_present_pipeline(&self.device, format, &self.present_layout, &self.present_shader, kind);
        self.present_pipelines.push((format, kind, pipeline.clone()));
        pipeline
    }
}

/// Bytes of the blocks the GPU allocator takes from the driver and suballocates, the smallest it accepts. With
/// [`wgpu::MemoryHints::MemoryUsage`] each new block doubles, up to 64 MiB, and much of the last one is held unused. A
/// larger resource gets memory of its own.
const MEMORY_BLOCK_BYTES: u64 = 4 << 20;

/// Bytes of one staging-belt chunk. A chunk holds several frames' constants and cloth vertices; larger writes get
/// their own chunks. Each frame closes its chunks (see [`crate::uploads::Uploads`]), so a few are alive at once.
const BELT_CHUNK_BYTES: u64 = 256 * 1024;

/// Picks the surface format, alpha mode and FIFO present mode from the adapter's capabilities for `surface`.
fn surface_setup(
    adapter: &wgpu::Adapter,
    surface: &wgpu::Surface<'_>,
    transparent: bool,
) -> Result<SurfaceSetup, RenderError> {
    let capabilities = surface.get_capabilities(adapter);
    let surface_format = [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Bgra8Unorm]
        .into_iter()
        .find(|format| capabilities.formats.contains(format))
        .ok_or_else(|| {
            RenderError(format!(
                "surface formats {:?} provide no required linear RGBA8/BGRA8 UNORM target",
                capabilities.formats
            ))
        })?;
    // A transparent surface (the startup splash) composites with the desktop when the platform offers an alpha
    // mode; otherwise it stays opaque and transparent pixels are black.
    let alpha_mode = if transparent {
        [wgpu::CompositeAlphaMode::PreMultiplied, wgpu::CompositeAlphaMode::PostMultiplied]
            .into_iter()
            .find(|mode| capabilities.alpha_modes.contains(mode))
            .unwrap_or(wgpu::CompositeAlphaMode::Opaque)
    } else {
        wgpu::CompositeAlphaMode::Opaque
    };
    if alpha_mode == wgpu::CompositeAlphaMode::Opaque
        && !capabilities.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque)
    {
        return Err(RenderError(format!(
            "surface alpha modes {:?} do not support opaque presentation",
            capabilities.alpha_modes
        )));
    }
    if !capabilities.present_modes.contains(&wgpu::PresentMode::Fifo) {
        return Err(RenderError("surface does not support required FIFO presentation".into()));
    }
    let see_through = [wgpu::CompositeAlphaMode::PreMultiplied, wgpu::CompositeAlphaMode::PostMultiplied]
        .into_iter()
        .find(|mode| capabilities.alpha_modes.contains(mode));
    Ok(SurfaceSetup {
        config: wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width: 1,
            height: 1,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: u32::from(DEFAULT_FRAME_LATENCY),
            alpha_mode,
            view_formats: Vec::new(),
            color_space: wgpu::SurfaceColorSpace::Auto,
        },
        present_modes: capabilities.present_modes,
        see_through,
    })
}

/// Runs `build` inside validation and out-of-memory error scopes; a scope error wins over `build`'s result.
pub(crate) fn with_error_scopes<T>(
    device: &wgpu::Device,
    what: &str,
    build: impl FnOnce() -> Result<T, RenderError>,
) -> Result<T, RenderError> {
    let out_of_memory_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let validation_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let result = build();
    let validation = block_on(validation_scope.pop());
    let out_of_memory = block_on(out_of_memory_scope.pop());
    if let Some(error) = validation {
        return Err(RenderError::context(format!("{what} (validation)"), error));
    }
    if let Some(error) = out_of_memory {
        return Err(RenderError::context(format!("{what} (out of memory)"), error));
    }
    result
}

struct ThreadWake(thread::Thread);
impl Wake for ThreadWake {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

/// Polls `future` to completion on this thread, parking while it is pending. The waker is made once per thread: a poll
/// that is ready at once (the error scopes of a draw) allocates nothing.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    thread_local! {
        static WAKER: Waker = Waker::from(Arc::new(ThreadWake(thread::current())));
    }
    WAKER.with(|waker| {
        let mut context = Context::from_waker(waker);
        let mut future = pin!(future);
        loop {
            match future.as_mut().poll(&mut context) {
                Poll::Ready(output) => return output,
                Poll::Pending => thread::park(),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(selection: Backend, windows: bool) -> Vec<&'static str> {
        plan(selection, windows).iter().map(|step| step.label).collect()
    }

    /// Hardware Direct3D 12 precedes OpenGL, with WARP after it, only on Windows.
    #[test]
    fn the_automatic_order_puts_direct3d_12_between_vulkan_and_opengl_on_windows_only() {
        assert_eq!(labels(Backend::Auto, true), ["Vulkan", "Direct3D 12", "OpenGL", "Direct3D 12 software (WARP)"]);
        assert_eq!(labels(Backend::Auto, false), ["Vulkan", "OpenGL"]);
        let software: Vec<_> = plan(Backend::Auto, true).iter().map(|step| step.software).collect();
        assert_eq!(software, [Software::Allowed, Software::Excluded, Software::Allowed, Software::Only]);
    }

    /// A named backend is one step and, for Direct3D 12, takes WARP when no hardware adapter exists.
    #[test]
    fn a_named_backend_is_one_step() {
        for windows in [false, true] {
            assert_eq!(labels(Backend::Vulkan, windows), ["Vulkan"]);
            assert_eq!(labels(Backend::OpenGl, windows), ["OpenGL"]);
            assert_eq!(plan(Backend::Dx12, windows), [DX12]);
            assert_eq!(DX12.software, Software::Allowed);
        }
    }

    /// `graphics.gpu` text is a case-insensitive substring of the adapter name.
    #[test]
    fn an_adapter_name_matches_by_case_insensitive_substring() {
        let check = |name: &str, wanted: &str, expected: bool| {
            assert_eq!(name_matches(name, &wanted.to_lowercase()), expected, "{wanted:?} in {name:?}");
        };
        check("Example Discrete GPU 1000", "example", true);
        check("Example Discrete GPU 1000", "DISCRETE gpu", true);
        check("Sample Integrated Graphics (DRV)", "graphics", true);
        check("llvmpipe (LLVM 19.1.0, 256 bits)", "LLVMpipe", true);
        check("Intel(R) UHD Graphics 630", "intel", true);
        check("Intel(R) UHD Graphics 630", "nvidia", false);
        check("Intel(R) UHD Graphics 630", "uhd 630", false);
    }

    /// A named adapter that is not found falls back to the profile's own preference with a warning naming it and
    /// the reason; a keyword choice has no fallback.
    #[test]
    fn only_a_missing_named_adapter_falls_back_to_auto_with_a_warning() {
        let check = |gpu: Gpu, profile: GpuProfile, expected: Option<wgpu::PowerPreference>| {
            let fallback = fallback(&gpu, profile, "no adapter named");
            match (fallback, expected) {
                (Some(fallback), Some(preference)) => {
                    assert!(matches!(fallback.choice, Choice::Power(p) if p == preference), "{gpu:?}");
                    assert!(fallback.warning.contains("no adapter named"), "{}", fallback.warning);
                    if let Gpu::Named(name) = &gpu {
                        assert!(fallback.warning.contains(name.as_str()), "{}", fallback.warning);
                    }
                }
                (None, None) => {}
                (found, _) => panic!("{gpu:?}: fallback is {}", found.is_some()),
            }
        };
        check(Gpu::Named("nvidia".into()), GpuProfile::Interactive, Some(wgpu::PowerPreference::HighPerformance));
        check(Gpu::Named("nvidia".into()), GpuProfile::Wallpaper, Some(wgpu::PowerPreference::LowPower));
        check(Gpu::Auto, GpuProfile::Interactive, None);
        check(Gpu::HighPerformance, GpuProfile::Wallpaper, None);
        check(Gpu::LowPower, GpuProfile::Interactive, None);
    }

    /// The keywords force a power preference for both profiles; `auto` keeps each profile's own.
    #[test]
    fn the_gpu_keywords_pick_the_power_preference() {
        use wgpu::PowerPreference::{HighPerformance, LowPower};
        let check = |gpu: Gpu, profile: GpuProfile, expected: wgpu::PowerPreference| {
            assert!(matches!(profile.choice(&gpu), Choice::Power(p) if p == expected), "{gpu:?} {profile:?}");
        };
        check(Gpu::Auto, GpuProfile::Interactive, HighPerformance);
        check(Gpu::Auto, GpuProfile::Wallpaper, LowPower);
        check(Gpu::HighPerformance, GpuProfile::Wallpaper, HighPerformance);
        check(Gpu::LowPower, GpuProfile::Interactive, LowPower);
        assert!(matches!(GpuProfile::Interactive.choice(&Gpu::Named("x".into())), Choice::Named("x")));
    }

    /// The effective sample count is the highest supported count not above the request, 1 when none; a reduced count
    /// carries a warning naming the request and what is used, a granted one none.
    #[test]
    fn the_effective_samples_are_the_highest_supported_count_not_above_the_request() {
        // (requested, supported counts, effective, the warning says)
        let table: [(u8, &[u32], u32, Option<&str>); 12] = [
            (1, &[2, 4, 8], 1, None),
            (2, &[2, 4, 8], 2, None),
            (4, &[2, 4, 8], 4, None),
            (8, &[2, 4, 8], 8, None),
            (8, &[2, 4], 4, Some("using 4")),
            (8, &[4], 4, Some("using 4")),
            (8, &[2], 2, Some("using 2")),
            (4, &[2, 8], 2, Some("using 2")),
            (4, &[8], 1, Some("without multisampling")),
            (2, &[4, 8], 1, Some("without multisampling")),
            (4, &[], 1, Some("without multisampling")),
            (1, &[], 1, None),
        ];
        for (requested, supported, effective, warning) in table {
            let (got, text) = resolve_samples(requested, |count| supported.contains(&count));
            assert_eq!(got, effective, "{requested} requested, {supported:?} supported");
            match (text, warning) {
                (None, None) => {}
                (Some(text), Some(expected)) => {
                    assert!(text.contains(expected) && text.contains("graphics.antialiasing"), "{text}");
                    assert!(text.contains(&format!("asks for {requested} samples")), "{text}");
                }
                (text, expected) => {
                    panic!("{requested} requested, {supported:?}: warning {text:?}, expected {expected:?}")
                }
            }
        }
    }

    #[test]
    fn room_shadows_need_vulkan_or_direct3d_12_with_depth_comparison_sampling() {
        use wgpu::{Backend, DownlevelFlags as Flags, TextureFormatFeatureFlags as Feature, TextureUsages as Usage};
        let compare = Flags::COMPARISON_SAMPLERS;
        let features = |usages, flags| wgpu::TextureFormatFeatures { allowed_usages: usages, flags };
        let depth = features(Usage::RENDER_ATTACHMENT | Usage::TEXTURE_BINDING, Feature::empty());
        let volume = features(Usage::TEXTURE_BINDING | Usage::COPY_DST, Feature::FILTERABLE);
        assert!(room_shadows_supported(Backend::Vulkan, compare, &depth, &volume));
        assert!(room_shadows_supported(Backend::Dx12, compare, &depth, &volume));
        assert!(!room_shadows_supported(Backend::Vulkan, Flags::empty(), &depth, &volume));
        assert!(!room_shadows_supported(Backend::Gl, compare, &depth, &volume));
        let read_only = features(Usage::TEXTURE_BINDING, Feature::empty());
        assert!(!room_shadows_supported(Backend::Vulkan, compare, &read_only, &volume), "a depth map to draw into");
        assert!(!room_shadows_supported(Backend::Vulkan, compare, &depth, &read_only), "a volume to write and filter");
    }

    #[test]
    fn a_large_shadow_frame_uses_one_staging_chunk() {
        let (mut context, _) = crate::tests::headless((4, 4));
        let draws = 12;
        let frame = 3 * 1024 * 1024;
        let cloth = 28;
        context.reserve_shadow_uploads([draws, frame, cloth].into_iter().map(crate::uploads::staging_bytes).sum());
        let alignment = wgpu::BufferSize::new(wgpu::MAP_ALIGNMENT).unwrap();
        let mut allocate = |size| {
            let slice = context.belt.allocate(wgpu::BufferSize::new(size).unwrap(), alignment);
            (slice.buffer().clone(), slice.offset())
        };
        let (first, _) = allocate(draws as u64);
        let (second, frame_offset) = allocate(frame as u64);
        let (third, cloth_offset) = allocate(cloth as u64);
        assert_eq!(first, second, "the shadow frame must not start a second remap");
        assert_eq!(first, third, "cloth must not start a second remap");
        assert_eq!(frame_offset, 16);
        assert_eq!(cloth_offset, 16 + frame as u64);
    }

    /// A sample count is available when the device may use it (the guaranteed 4, or any with the adapter's own format
    /// features) and the colour format can be rendered to, resolved and sampled that often, and the depth format too.
    #[test]
    fn a_sample_count_is_available_only_when_every_requirement_holds() {
        use wgpu::{TextureFormatFeatureFlags as Flag, TextureFormatFeatures, TextureUsages};
        let render = TextureUsages::RENDER_ATTACHMENT;
        let features = |allowed_usages, flags| TextureFormatFeatures { allowed_usages, flags };
        let all = Flag::MULTISAMPLE_X2 | Flag::MULTISAMPLE_X4 | Flag::MULTISAMPLE_X8;
        let color = features(render, all | Flag::MULTISAMPLE_RESOLVE);
        let depth = features(render, all);
        let check = |what: &str, count, specific, color: &TextureFormatFeatures, depth: &TextureFormatFeatures, ok| {
            assert_eq!(supported_samples(count, specific, color, depth), ok, "{what}");
        };
        check("the guaranteed count needs no feature", 4, false, &color, &depth, true);
        check("2 needs the adapter's own features", 2, false, &color, &depth, false);
        check("8 needs the adapter's own features", 8, false, &color, &depth, false);
        check("2 with the features", 2, true, &color, &depth, true);
        check("8 with the features", 8, true, &color, &depth, true);
        check("depth without the count", 8, true, &color, &features(render, Flag::MULTISAMPLE_X4), false);
        check("depth without any count", 4, false, &color, &features(render, Flag::empty()), false);
        check(
            "colour without the count",
            8,
            true,
            &features(render, Flag::MULTISAMPLE_X4 | Flag::MULTISAMPLE_RESOLVE),
            &depth,
            false,
        );
        check("colour that cannot resolve", 4, false, &features(render, all), &depth, false);
        check(
            "colour that cannot be rendered to",
            4,
            false,
            &features(TextureUsages::TEXTURE_BINDING, all | Flag::MULTISAMPLE_RESOLVE),
            &depth,
            false,
        );
    }
}
