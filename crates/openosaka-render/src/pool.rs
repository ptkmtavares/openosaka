use std::{fmt, sync::Arc};

use openosaka_config::{Backend, Fit, Gpu};
use wgpu::rwh::{HasDisplayHandle, HasWindowHandle};

use crate::{
    EffectivePresentMode, GpuContext, GpuProfile, PresentModeRequest, Presenter, RenderError, RenderOptions,
    SceneQuality,
};

/// What every output of one wallpaper run has in common.
#[derive(Debug, Clone)]
pub struct OutputSettings {
    /// The virtual original canvas whose aspect the scene keeps (see [`crate::scene_layout`]).
    pub canvas: (u32, u32),
    /// How the canvas is fitted into an output of another aspect.
    pub fit: Fit,
    /// The graphics backend choice, applied when the pool has to create a context.
    pub backend: Backend,
    /// Which GPU the pool's contexts run on (`graphics.gpu`), applied when the pool has to create a context.
    pub gpu: Gpu,
    /// The scene's texture and multisampling quality (mip chains, anisotropy, bias, compression, multisampling),
    /// applied when the pool has to create a context.
    pub quality: SceneQuality,
    /// The present mode every new presenter asks for.
    pub present: PresentModeRequest,
    /// How each new presenter draws the 3D view: size, filter, anti-aliasing, sharpening, grading and scene sharing.
    pub render: RenderOptions,
}

/// The [`GpuContext`]s of a wallpaper run (one per adapter that can present to the outputs), shared by every output.
///
/// Outputs that live next to the pool must be declared before it: a [`Presenter`] drops before the context whose
/// device it uses.
#[derive(Default)]
pub struct GpuPool {
    contexts: Vec<GpuContext>,
}

/// A presenter the pool made for one output.
pub struct PooledOutput {
    /// The presentation target of the output.
    pub presenter: Presenter,
    /// Index of the context `presenter` belongs to: [`GpuPool::context`] and [`GpuPool::context_mut`] take it.
    pub context: usize,
    /// `true` when `presenter` joined a context an earlier output created; `false` when the pool created it.
    pub shared: bool,
    /// The present mode the surface is configured with, which may differ from the one requested.
    pub present_mode: EffectivePresentMode,
}

/// Why [`GpuPool::attach`] failed; each variant names the step.
#[derive(Debug)]
pub enum PoolError {
    /// An existing context failed while adding the target (not merely unable to present to it).
    Attach {
        /// The context that failed.
        index: usize,
        /// What it reported.
        source: RenderError,
    },
    /// No context could present to the target and creating one failed.
    Create(RenderError),
    /// The scene target could not follow the render options.
    RenderOptions(RenderError),
    /// The surface rejected the requested present mode.
    PresentMode(RenderError),
}

impl fmt::Display for PoolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Attach { index, source } => write!(f, "attaching to GPU context {index}: {source}"),
            Self::Create(source) => write!(f, "initializing renderer: {source}"),
            Self::RenderOptions(source) => write!(f, "sizing the scene target: {source}"),
            Self::PresentMode(source) => write!(f, "setting present mode: {source}"),
        }
    }
}

impl std::error::Error for PoolError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Attach { source, .. }
            | Self::Create(source)
            | Self::RenderOptions(source)
            | Self::PresentMode(source) => Some(source),
        }
    }
}

impl GpuPool {
    /// An empty pool; the first [`GpuPool::attach`] creates the first context.
    pub const fn new() -> Self {
        Self { contexts: Vec::new() }
    }

    /// Adds `window` as a presentation target: it joins the first context whose adapter can present to it, so scene
    /// textures and geometry are uploaded once per context and not once per output; only when none can, a context is
    /// created with [`GpuProfile::Wallpaper`] and `settings`. `window` and `display` are any native presentation
    /// target (see [`GpuContext::new`]); `surface` is the physical extent of the output.
    pub fn attach<W, D>(
        &mut self,
        window: Arc<W>,
        display: D,
        surface: (u32, u32),
        settings: &OutputSettings,
    ) -> Result<PooledOutput, PoolError>
    where
        W: HasWindowHandle + HasDisplayHandle + Send + Sync + 'static,
        D: HasDisplayHandle + fmt::Debug + Clone + Send + Sync + 'static,
    {
        let mut attached = None;
        for (index, context) in self.contexts.iter().enumerate() {
            let presenter = context
                .attach(Arc::clone(&window), surface, settings.canvas, settings.fit)
                .map_err(|source| PoolError::Attach { index, source })?;
            if let Some(presenter) = presenter {
                attached = Some((index, presenter));
                break;
            }
        }
        let (context, mut presenter, shared) = match attached {
            Some((index, presenter)) => (index, presenter, true),
            None => {
                let (context, presenter) = GpuContext::new(
                    window,
                    display,
                    surface,
                    settings.canvas,
                    settings.fit,
                    settings.backend,
                    GpuProfile::Wallpaper,
                    &settings.gpu,
                    settings.quality,
                )
                .map_err(PoolError::Create)?;
                self.contexts.push(context);
                (self.contexts.len() - 1, presenter, false)
            }
        };
        presenter.set_render_options(settings.render).map_err(PoolError::RenderOptions)?;
        let present_mode = presenter.set_present_mode(settings.present).map_err(PoolError::PresentMode)?;
        Ok(PooledOutput { presenter, context, shared, present_mode })
    }

    /// The context at `index`, an index [`PooledOutput::context`] returned.
    pub fn context(&self, index: usize) -> &GpuContext {
        &self.contexts[index]
    }

    /// [`GpuPool::context`], mutable: drawing takes it.
    pub fn context_mut(&mut self, index: usize) -> &mut GpuContext {
        &mut self.contexts[index]
    }

    /// Whether any context runs on a software adapter ([`crate::AdapterKind::Software`]). The wallpaper keeps such a
    /// pool through its pauses: freeing a software rasterizer's memory returns almost nothing (see
    /// `PauseReason::releases_gpu` in the wallpaper).
    pub fn has_software_adapter(&self) -> bool {
        self.contexts.iter().any(|context| context.adapter_kind() == crate::AdapterKind::Software)
    }

    /// Drops every context. Every presenter made by the pool must be gone first.
    pub fn clear(&mut self) {
        self.contexts.clear();
    }
}
