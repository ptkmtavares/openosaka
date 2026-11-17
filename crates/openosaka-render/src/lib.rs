//! Shared native renderer for prepared, source-derived Osaka scenes.
//!
//! One [`GpuContext`] owns the wgpu instance, adapter and device and uploads the scene (textures, geometry,
//! pipelines) once; each presentation target is a [`Presenter`] drawn through it, so several wallpaper outputs
//! share one GPU copy, and presenters of one context with the same content rectangle share one scene target
//! ([`GpuContext::draw_shared`] draws a frame into it once). Modules:
//! - `layout`: content rectangle, scene layout and canvas region of a surface (pure, tested);
//! - `context`: [`GpuContext`], backend/adapter/device creation, [`GpuProfile`];
//! - `pool`: [`GpuPool`], the contexts of a wallpaper run shared by its outputs;
//! - `presenter`: [`Presenter`], surface configuration, resize, the present pass's source;
//! - `group`: the scene target, constants and drawn frame of the presenters that share a scene (the same extent, or with
//!   `share_scene` a larger one of the same shape);
//! - `resources`: `SceneResources`, geometry and texture upload;
//! - `pipelines`: bind layouts, pipelines and vertex layouts;
//! - `constants`: `UniformSlots` (one set per group) and the per-draw constant block;
//! - `uploads`: the buffer writes of a frame, through a staging belt;
//! - `draws`: encoding of a scene's draws, and the render bundle that retains them between presents;
//! - `validate`: draw validation against the source contract;
//! - `frame`: `GpuContext::draw` and `draw_shared`; `readback`: `GpuContext::readback_rgba`;
//! - `stage`: the full-size image of a presenter whose scene target is smaller than its rectangle, where the 2D interface
//!   is drawn at the full size (`display.render_scale`);
//! - `splash`: the startup splash window.
//!
//! Depends on `openosaka-scene` (prepared scenes) and `openosaka-config` (`Backend`, `Fit`); no simulation or audio.

mod constants;
mod context;
mod draws;
mod frame;
mod group;
mod layout;
mod pipelines;
mod pool;
mod presenter;
mod readback;
mod resources;
mod splash;
mod stage;
mod transcode;
mod uploads;
mod validate;

#[cfg(test)]
mod tests;

/// Bytes in one RGBA8 pixel.
pub(crate) const RGBA_BYTES: usize = 4;
/// Alpha byte of an opaque RGBA8 pixel.
pub(crate) const OPAQUE_ALPHA: u8 = 255;

use openosaka_config::TextureCompression;

pub use context::{AdapterKind, GpuContext, GpuMemory, GpuProfile, SceneTextures};
pub use layout::{canvas_region, present_rect, scene_extent, scene_layout};
pub use pool::{GpuPool, OutputSettings, PoolError, PooledOutput};
pub use presenter::{Presenter, RenderOptions};
pub use splash::Splash;
/// The raw-window-handle version wgpu speaks: frontends implement or read window handles through it, so they need no
/// `raw-window-handle` dependency of their own and can never mismatch the renderer's version.
pub use wgpu::rwh;

/// How scene textures are uploaded and sampled (`mipmaps` and `texture_compression` settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureSampling {
    /// Scene textures upload the content's whole mip chain and are sampled trilinearly; UI and mask textures stay
    /// level 0. `false`: every texture is level 0 only, the original's one-level footprint.
    pub mipmaps: bool,
    /// Whether textures stored as UASTC may be uploaded as BC7 (on a device that supports it and is not a software
    /// rasterizer) instead of the RGBA8 they decode to.
    pub compression: TextureCompression,
}

impl TextureSampling {
    /// The original's sampling: level 0 only, and the pixels the content decodes to.
    pub const LEVEL_ZERO: Self = Self { mipmaps: false, compression: TextureCompression::Off };
}

/// What one `GpuContext::draw` call did: what reached the GPU, and why a frame was skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresentedFrame {
    /// The source and presentation passes were submitted to the queue.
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
    /// Fullscreen presentation passes, separate from source draws: one, that copies or stretches the scene target (the
    /// image's own pass for a presenter with no surface), and a second when a frame's 2D interface was drawn into the
    /// presenter's stage and the stage is copied to the surface.
    pub presentation_draw_count: u8,
}

/// The present mode a caller asks for; the surface reports the mode it actually uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentModeRequest {
    /// Wait for the vertical blank: no tearing.
    Vsync,
    /// Present without waiting for the vertical blank: may tear.
    NoVsync,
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
