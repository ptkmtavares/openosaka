//! One output of the wallpaper: its renderer and frame pacing, and [`Native`], what a window system provides for it.

use std::{
    fmt,
    sync::Arc,
    time::{Duration, Instant},
};

use openosaka_config::RENDER_SCALE_UNIT;
use openosaka_render::{
    GpuContext, GpuPool, OutputSettings, PresentedFrame, Presenter, RenderError, canvas_region,
    rwh::{HasDisplayHandle, HasWindowHandle},
    scene_extent, scene_layout,
};
use openosaka_runtime::{Frame, pacer::Pacer};
use openosaka_scene::scene::{PreparedScene, SceneAssets};

use super::{
    pause::{PauseReason, Picture, Windows},
    stats::Stats,
};

/// Delay before retrying a draw that produced no frame (the surface is occluded or no image was acquired in time).
const RETRY: Duration = Duration::from_millis(100);

/// What a window system provides for one output. The presentation owns the renderer, the pacing and the pause; the
/// implementor owns the surface and whatever else its window system keeps about the output. The defaulted methods
/// are for window systems that have something to say about when a surface takes a frame.
pub(crate) trait Native {
    /// What a presenter is attached to.
    type Surface: HasWindowHandle + HasDisplayHandle + Send + Sync + 'static;
    /// The display handle of the GPU context.
    type Display: HasDisplayHandle + fmt::Debug + Clone + Send + Sync + 'static;

    /// The surface to present to, with its display; `None` while the output has none.
    fn surface(&self) -> Option<(Arc<Self::Surface>, Self::Display)>;

    /// Physical pixels to draw at; `(0, 0)` while there is nothing to draw on (no window yet, or minimised).
    fn size(&self) -> (u32, u32);

    /// Another window hides the whole output.
    fn covered(&self) -> bool;

    /// What the line that reports a new renderer says about the size besides the pixels.
    fn detail(&self) -> String {
        String::new()
    }

    /// Whether the window system takes a frame now. While it does not, its next event wakes the loop.
    fn ready(&self) -> bool {
        true
    }

    /// Asks a covered output to tell when it shows again.
    fn probe(&mut self) {}

    /// Applies surface state that takes effect with the frame about to be presented; `output` names it in warnings.
    ///
    /// # Errors
    /// The window system refused the state; the message ends the wallpaper.
    fn prepare_commit(&mut self, _output: &str) -> Result<(), String> {
        Ok(())
    }

    /// A frame was presented.
    fn presented(&mut self) {}

    /// What is on screen is stale or gone: take a frame as soon as possible.
    fn redraw(&mut self) {}

    /// Applies the passage of time; returns when to be asked again.
    fn tick(&mut self, _now: Instant) -> Option<Instant> {
        None
    }
}

/// What every output draws with.
pub(super) struct Renderer<'a, 's> {
    pub pool: &'a mut GpuPool,
    pub settings: &'a OutputSettings,
    pub assets: &'s SceneAssets,
    pub stats: &'a mut Stats,
}

/// What an output waits for after it was served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// A frame newer than the one it shows.
    Frame,
    /// The frame cap or a retry: serve it again at this time.
    At(Instant),
    /// Its window system: a resize, a frame callback or an uncovering.
    Window,
}

/// One output of the wallpaper.
pub(crate) struct Screen<N> {
    /// Declared before `native`: the presenter and its surface drop before the window they present to.
    presenter: Option<Presenter>,
    /// The window system's side of the output.
    pub(crate) native: N,
    name: String,
    /// Index in the pool of the context `presenter` belongs to.
    context: usize,
    /// Physical size of `presenter`.
    size: (u32, u32),
    pub(super) pacer: Pacer,
    retry_at: Option<Instant>,
    /// `(producer_id, revision)` of the frame on screen; `None` once it is stale.
    shown: Option<(u64, u64)>,
    /// A frame was presented since the output got its window: it holds a picture a pause can leave up.
    drawn: bool,
    /// What is on screen no longer holds (the size, the settings or the exposed area changed): a frozen output draws
    /// once more.
    repaint: bool,
    /// What other applications' windows do on this output, as the window system observes them.
    pub(crate) windows: Windows,
    /// What the conditions make of the picture, as last applied, and why it is not drawn.
    picture: Picture,
    reason: Option<PauseReason>,
}

impl<N: Native> Screen<N> {
    pub(super) fn new(name: String, native: N, interval: Option<Duration>) -> Self {
        Self {
            presenter: None,
            native,
            name,
            context: 0,
            size: (0, 0),
            pacer: Pacer::new(interval),
            retry_at: None,
            shown: None,
            drawn: false,
            repaint: false,
            windows: Windows::default(),
            picture: Picture::Run,
            reason: None,
        }
    }

    /// The windows on this output; a window that covers it counts as full screen.
    pub(super) fn occupants(&self) -> Windows {
        Windows { fullscreen: self.windows.fullscreen || self.native.covered(), ..self.windows }
    }

    /// The picture as last applied, with why it is not drawn.
    pub(super) fn picture(&self) -> (Picture, Option<PauseReason>) {
        (self.picture, self.reason)
    }

    /// Applies what the conditions ask of the picture: a stop releases the presenter (not on a `software` adapter), a
    /// return draws the current frame. With `several` outputs each one reports its own changes.
    pub(super) fn apply(&mut self, picture: Picture, reason: Option<PauseReason>, software: bool, several: bool) {
        self.reason = reason;
        if picture == self.picture {
            return;
        }
        self.picture = picture;
        if several {
            match reason.filter(|_| picture != Picture::Run) {
                Some(reason) => println!("output {}: not drawn: {reason}", self.name),
                None => println!("output {}: drawn again", self.name),
            }
        }
        match picture {
            Picture::Run => self.invalidate(),
            Picture::Stop if !software => self.release(),
            Picture::Stop | Picture::Pause => {}
        }
    }

    /// The monitor name, for the log lines.
    #[cfg(target_os = "linux")]
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// Names an output whose name arrived after its window.
    #[cfg(target_os = "linux")]
    pub(crate) fn rename(&mut self, name: String) {
        self.name = name;
    }

    pub(super) fn drawn(&self) -> bool {
        self.drawn
    }

    /// The name with the presenter, for the settings that apply to it.
    pub(super) fn presented_by(&mut self) -> (&str, Option<&mut Presenter>) {
        (&self.name, self.presenter.as_mut())
    }

    /// Draws the current frame again: what is on screen no longer holds.
    pub(crate) fn invalidate(&mut self) {
        self.shown = None;
        self.repaint = true;
        self.native.redraw();
    }

    /// Drops the presenter. The surface keeps its last picture; the next draw builds a presenter again.
    pub(super) fn release(&mut self) {
        if let Some(mut presenter) = self.presenter.take() {
            presenter.release_surface();
        }
        self.size = (0, 0);
        self.shown = None;
    }

    /// Releases the surface ahead of the other outputs' teardown; the presenter drops with the screen.
    pub(super) fn release_surface(&mut self) {
        if let Some(presenter) = self.presenter.as_mut() {
            presenter.release_surface();
        }
    }

    /// The window is gone: nothing of this output is on screen.
    #[cfg(windows)]
    pub(crate) fn lose_window(&mut self) {
        self.release();
        self.drawn = false;
    }

    /// Whether a frozen output still waits to replace a picture that no longer holds.
    pub(super) fn repainting(&self) -> bool {
        self.repaint && self.drawn && !self.native.covered()
    }

    /// Presents `frame` when the output is due one, and says what it waits for next. `now` is the time of the loop's
    /// turn, the same for every output, so that outputs under one cap stay due together. An output that is not drawn
    /// draws only to replace a stale picture, and asks a cover to tell when it goes.
    pub(super) fn serve(
        &mut self,
        renderer: &mut Renderer<'_, '_>,
        frame: Option<&Frame<'_>>,
        now: Instant,
    ) -> Result<Next, String> {
        if self.picture != Picture::Run && !self.repainting() {
            if self.native.covered() {
                self.native.probe();
            }
            return Ok(Next::Window);
        }
        if !self.native.ready() {
            return Ok(Next::Window);
        }
        if let Some(at) = self.held_until(now) {
            return Ok(Next::At(at));
        }
        let size = self.native.size();
        if size.0 == 0 || size.1 == 0 {
            return Ok(Next::Window);
        }
        let Some(frame) = frame else { return Ok(Next::Frame) };
        let key = (frame.scene.producer_id, frame.scene.revision);
        if self.shown == Some(key) && size == self.size {
            return Ok(Next::Frame);
        }
        let attached = self.presenter.is_none().then(Instant::now);
        let presenter = match &mut self.presenter {
            Some(presenter) => {
                if size != self.size {
                    if let Err(error) = presenter.resize(size.0, size.1) {
                        openosaka_runtime::warning!("startup", "output {}: resizing renderer: {error}", self.name);
                    } else if let Some(warning) = presenter.take_scale_warning() {
                        openosaka_runtime::warning!("startup", "output {}: {warning}", self.name);
                    }
                }
                presenter
            }
            none => {
                let Some((surface, display)) = self.native.surface() else { return Ok(Next::Window) };
                let (presenter, context) = attach(renderer, &self.name, surface, display, size, &self.native.detail())?;
                self.context = context;
                none.insert(presenter)
            }
        };
        self.size = size;
        if presenter.canvas() != frame.canvas {
            presenter
                .set_canvas(frame.canvas)
                .map_err(|error| format!("{}: canvas {}x{}: {error}", self.name, frame.canvas.0, frame.canvas.1))?;
        }
        self.native.prepare_commit(&self.name).map_err(|error| format!("{}: {error}", self.name))?;
        let context = renderer.pool.context_mut(self.context);
        let drawn = draw(context, presenter, renderer.assets, &frame.scene)
            .map_err(|error| format!("{}: drawing frame: {error}", self.name))?;
        for warning in context.take_effect_warnings() {
            openosaka_runtime::warning!("graphics", "output {}: {warning}", self.name);
        }
        if !drawn.presented {
            // Nothing was committed, so the window system has nothing to answer: try again shortly.
            let at = Instant::now() + RETRY;
            self.retry_at = Some(at);
            return Ok(Next::At(at));
        }
        if let Some(started) = attached {
            println!("output {}: GPU context built and first frame presented in {:?}", self.name, started.elapsed());
        }
        self.native.presented();
        self.shown = Some(key);
        self.drawn = true;
        self.repaint = false;
        self.retry_at = None;
        self.pacer.presented(now);
        renderer.stats.present();
        Ok(match self.held_until(now) {
            _ if !self.native.ready() => Next::Window,
            Some(at) => Next::At(at),
            None => Next::Frame,
        })
    }

    /// When the frame cap or a failed draw lets the output draw again, `None` if it may now.
    fn held_until(&self, now: Instant) -> Option<Instant> {
        [self.pacer.wait_until(now), self.retry_at.filter(|at| *at > now)].into_iter().flatten().max()
    }
}

/// Makes the presenter of an output, on a context of the pool that can present to it, and reports it.
fn attach<S, D>(
    renderer: &mut Renderer<'_, '_>,
    name: &str,
    surface: Arc<S>,
    display: D,
    size: (u32, u32),
    detail: &str,
) -> Result<(Presenter, usize), String>
where
    S: HasWindowHandle + HasDisplayHandle + Send + Sync + 'static,
    D: HasDisplayHandle + fmt::Debug + Clone + Send + Sync + 'static,
{
    let settings = renderer.settings;
    let mut pooled =
        renderer.pool.attach(surface, display, size, settings).map_err(|error| format!("{name}: {error}"))?;
    let context = renderer.pool.context(pooled.context);
    if !pooled.shared {
        for warning in context.warnings() {
            openosaka_runtime::warning!("startup", "{warning}");
        }
    }
    if let Some(warning) = pooled.presenter.take_scale_warning() {
        openosaka_runtime::warning!("startup", "output {name}: {warning}");
    }
    let layout = scene_layout(settings.canvas, size, settings.fit);
    println!(
        "output {name}: {}x{}{detail}, fit {:?}, scene {layout:?}, canvas region {:?}, canvas {}x{}, present {:?}, renderer {:?} on {}",
        size.0,
        size.1,
        settings.fit,
        canvas_region(settings.canvas, size, settings.fit),
        settings.canvas.0,
        settings.canvas.1,
        pooled.present_mode,
        context.backend(),
        context.device_name(),
    );
    println!("output {name}: {} GPU context {}", if pooled.shared { "shared" } else { "new" }, pooled.context);
    if let Some((rect, _)) = layout {
        let scale_milli = pooled.presenter.render_scale_milli();
        let (width, height) = scene_extent((rect.2, rect.3), scale_milli);
        println!(
            "output {name}: render scale {:.3}, scene target {width}x{height}, shares a larger output's scene when it has the shape",
            f64::from(scale_milli) / f64::from(RENDER_SCALE_UNIT),
        );
    }
    Ok((pooled.presenter, pooled.context))
}

/// Draws `scene` on `presenter`, once more when its surface turned out to be outdated.
fn draw(
    context: &mut GpuContext,
    presenter: &mut Presenter,
    assets: &SceneAssets,
    scene: &PreparedScene<'_, '_>,
) -> Result<PresentedFrame, RenderError> {
    let drawn = context.draw_shared(presenter, assets, scene, None)?;
    if drawn.skipped_outdated { context.draw_shared(presenter, assets, scene, None) } else { Ok(drawn) }
}
