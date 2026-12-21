//! `debug bench --render`: draws each frame on an offscreen GPU renderer, the way the window draws it, so that the
//! allocations and the time of `GpuContext::draw` are measured too.
//!
//! Only the draw call is timed and counted. The context, its pipelines and the upload of the scene's textures are the
//! one-time GPU setup: the first frame is drawn before the timing starts (see [`Renderer::is_warm`]). After each timed
//! draw the frame is read back, which makes the GPU finish it, so one frame's work never waits behind the previous
//! one's; the readback is outside the measurement.
#[cfg(not(feature = "window"))]
pub(super) use off::{Interface, Renderer, available, tune};
#[cfg(feature = "window")]
pub(super) use on::{Interface, Renderer, available, tune};

#[cfg(feature = "window")]
mod on {
    use std::hint::black_box;

    use openosaka_render::{GpuContext, GpuProfile, Presenter, RenderOptions, SceneQuality, UiPaint, debug::PassTimes};
    use openosaka_runtime::session::SessionError;
    use openosaka_scene::scene::{PreparedScene, SceneAssets};

    use crate::debug::{engine::Setup, power::Adapter};

    /// The menu's interface frame the renderer draws over a scene.
    pub(in crate::debug::bench) type Interface = openosaka_menu::Frame;

    /// Whether `--render` runs: this build has the renderer, so what was asked for.
    pub(in crate::debug::bench) fn available(requested: bool) -> bool {
        requested
    }

    /// Tunes the shader constants of the renderers made from now on; no values leave every default.
    pub(in crate::debug::bench) fn tune(values: &[(String, f32)]) -> Result<(), String> {
        openosaka_render::debug::tune::set(values).map_err(|error| format!("--tune: {error}"))
    }

    /// An offscreen renderer of the canvas size.
    pub(in crate::debug::bench) struct Renderer {
        /// Declared first so it drops before its context.
        presenter: Presenter,
        context: GpuContext,
        warm: bool,
    }

    impl Renderer {
        /// The renderer for a canvas of `size`, using the configured backend, scene quality and presentation options.
        /// With `time_passes` the context times the passes of every frame on the GPU, when the adapter can.
        pub(in crate::debug::bench) fn new(
            size: (u32, u32),
            setup: &Setup,
            time_passes: bool,
        ) -> Result<Self, SessionError> {
            let quality = SceneQuality { time_passes, ..SceneQuality::from_settings(&setup.resolved) };
            let (context, mut presenter) = GpuContext::headless(
                size,
                setup.resolved.graphics.backend,
                GpuProfile::Interactive,
                &setup.resolved.graphics.gpu,
                quality,
            )
            .map_err(|error| SessionError::new(format!("creating the offscreen renderer: {error}")))?;
            for warning in context.warnings() {
                openosaka_runtime::warning!("tools", "{warning}");
            }
            presenter
                .set_render_options(RenderOptions::from_settings(&setup.resolved))
                .map_err(|error| SessionError::new(format!("sizing the offscreen scene target: {error}")))?;
            if let Some(warning) = presenter.take_scale_warning() {
                openosaka_runtime::warning!("tools", "{warning}");
            }
            Ok(Self { presenter, context, warm: false })
        }

        /// Whether a frame was drawn already: the first draw builds the GPU copy of the scene.
        pub(in crate::debug::bench) fn is_warm(&self) -> bool {
            self.warm
        }

        /// The adapter the offscreen context runs on.
        pub(in crate::debug::bench) fn adapter(&self) -> Adapter {
            Adapter::of(&self.context)
        }

        /// How long the GPU spent on each part of the last frame; `None` without `time_passes` or timestamp queries.
        pub(in crate::debug::bench) fn pass_times(&self) -> Option<PassTimes> {
            self.context.last_pass_times()
        }

        /// What the context's GPU allocator holds, `(allocated, reserved)`; `None` on a backend that does not report it.
        pub(in crate::debug::bench) fn gpu_bytes(&self) -> Option<(u64, u64)> {
            self.context.memory().map(|memory| (memory.allocated_bytes, memory.reserved_bytes))
        }

        /// The scene's textures on the GPU, `(textures, of them BC7, bytes)`; `None` before the first draw.
        pub(in crate::debug::bench) fn scene_textures(&self) -> Option<(usize, usize, u64)> {
            self.context.scene_textures().map(|textures| (textures.textures, textures.compressed, textures.bytes))
        }

        /// Draws `scene` with `overlay` over it, and the menu's `interface` over that.
        pub(in crate::debug::bench) fn draw(
            &mut self,
            assets: &SceneAssets,
            scene: &PreparedScene<'_, '_>,
            overlay: Option<(&SceneAssets, &PreparedScene<'_, '_>)>,
            interface: Option<&mut Interface>,
        ) -> Result<(), SessionError> {
            let drawn = match interface {
                Some(frame) => {
                    let mut paint = UiPaint {
                        primitives: &frame.primitives,
                        textures: &mut frame.textures,
                        pixels_per_point: frame.pixels_per_point,
                        reuse_scene: false,
                    };
                    self.context.draw_with_ui(&mut self.presenter, assets, scene, overlay, &mut paint)
                }
                None => self.context.draw(&mut self.presenter, assets, scene, overlay),
            }
            .map_err(|error| SessionError::new(format!("drawing the frame: {error}")))?;
            if !drawn.submitted {
                return Err(SessionError::new("the renderer drew nothing"));
            }
            self.warm = true;
            Ok(())
        }

        /// Lets go of what drawing the menu built, as the window does once the menu has slid away.
        pub(in crate::debug::bench) fn release_ui(&mut self) {
            self.context.release_ui();
        }

        /// Waits for the GPU to finish the last frame by reading it back.
        pub(in crate::debug::bench) fn settle(&mut self) -> Result<(), SessionError> {
            let rgba = self
                .context
                .readback_rgba(&mut self.presenter)
                .map_err(|error| SessionError::new(format!("reading back the frame: {error}")))?;
            black_box(rgba);
            Ok(())
        }
    }
}

#[cfg(not(feature = "window"))]
mod off {
    use openosaka_runtime::session::SessionError;
    use openosaka_scene::scene::{PreparedScene, SceneAssets};

    use crate::debug::{engine::Setup, power::Adapter};

    /// There is no interface without a window.
    pub(in crate::debug::bench) type Interface = std::convert::Infallible;

    /// Without a renderer there are no pass times.
    #[derive(Clone, Copy)]
    pub(in crate::debug::bench) struct PassTimes;

    impl PassTimes {
        pub(in crate::debug::bench) fn micros(&self) -> [f64; 5] {
            [0.0; 5]
        }
    }

    /// Whether `--render` runs: never, and a request for it is warned about (`compiled_out`).
    pub(in crate::debug::bench) fn available(requested: bool) -> bool {
        if requested {
            crate::compiled_out("window", "`--render`");
        }
        false
    }

    /// Without a renderer there is nothing to tune: a `--tune` is refused.
    pub(in crate::debug::bench) fn tune(values: &[(String, f32)]) -> Result<(), String> {
        if values.is_empty() { Ok(()) } else { Err("--tune needs the `window` feature".into()) }
    }

    /// There is no renderer in this build: `--render` is refused before a bench starts, so none is ever made.
    pub(in crate::debug::bench) enum Renderer {}

    impl Renderer {
        pub(in crate::debug::bench) fn new(_: (u32, u32), _: &Setup, _: bool) -> Result<Self, SessionError> {
            Err(SessionError::new("this build has no `window` feature"))
        }

        pub(in crate::debug::bench) fn pass_times(&self) -> Option<PassTimes> {
            match *self {}
        }

        pub(in crate::debug::bench) fn is_warm(&self) -> bool {
            match *self {}
        }

        pub(in crate::debug::bench) fn adapter(&self) -> Adapter {
            match *self {}
        }

        pub(in crate::debug::bench) fn gpu_bytes(&self) -> Option<(u64, u64)> {
            match *self {}
        }

        pub(in crate::debug::bench) fn scene_textures(&self) -> Option<(usize, usize, u64)> {
            match *self {}
        }

        pub(in crate::debug::bench) fn draw(
            &mut self,
            _: &SceneAssets,
            _: &PreparedScene<'_, '_>,
            _: Option<(&SceneAssets, &PreparedScene<'_, '_>)>,
            _: Option<&mut Interface>,
        ) -> Result<(), SessionError> {
            match *self {}
        }

        pub(in crate::debug::bench) fn release_ui(&mut self) {
            match *self {}
        }

        pub(in crate::debug::bench) fn settle(&mut self) -> Result<(), SessionError> {
            match *self {}
        }
    }
}
