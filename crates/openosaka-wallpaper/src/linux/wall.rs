//! Per-output state and the present scheduler.

use super::*;

/// Fractional-scale units per logical pixel: the `wp_fractional_scale` numerator is over 120.
const SCALE_UNITS: u32 = 120;

/// Delay before retrying a draw that produced no frame (surface occluded or acquire timeout).
const RETRY: Duration = Duration::from_millis(100);

/// Size in physical pixels of a `logical` layer surface at the given scale. `scale120` is the
/// fractional-scale numerator over 120 (`round(logical * scale / 120)` as in the protocol).
fn physical_size(logical: (u32, u32), scale120: u32) -> (u32, u32) {
    let scale = |v: u32| (u64::from(v) * u64::from(scale120) + u64::from(SCALE_UNITS / 2)) as u32 / SCALE_UNITS;
    (scale(logical.0), scale(logical.1))
}

impl Drop for Out {
    fn drop(&mut self) {
        // The presenter (wgpu surface) goes first, then the protocol objects that depend on the surface.
        self.presenter.take();
        if let Some(viewport) = self.viewport.take() {
            viewport.destroy();
        }
        if let Some(fractional) = self._fractional.take() {
            fractional.destroy();
        }
    }
}

pub(super) struct Out {
    // Fields drop in order: the presenter (and its wgpu surface) before the layer surface.
    pub(super) presenter: Option<Presenter>,
    /// Index into `Wall::contexts` of the context `presenter` belongs to.
    pub(super) context: usize,
    pub(super) wl_output: wl_output::WlOutput,
    pub(super) name: String,
    pub(super) layer: LayerSurface,
    /// Kept alive so preferred-scale events keep coming.
    pub(super) _fractional: Option<WpFractionalScaleV1>,
    pub(super) viewport: Option<WpViewport>,
    /// Surface size from the last configure (surface-local units).
    pub(super) logical: (u32, u32),
    /// wp_fractional_scale preferred scale in 120ths; `None` = integer scale.
    pub(super) scale120: Option<u32>,
    pub(super) int_scale: u32,
    pub(super) configured: bool,
    /// A frame callback arrived (or nothing was drawn yet): the next present may happen.
    pub(super) ready: bool,
    /// A `wl_surface.frame` callback is outstanding; never request a second one before it fires.
    pub(super) frame_pending: bool,
    pub(super) retry_at: Option<Instant>,
    /// Physical size the presenter and the surface scale currently use.
    pub(super) applied: (u32, u32),
    pub(super) pacer: Pacer,
    /// `(producer_id, revision)` of the frame last presented here.
    pub(super) shown: Option<(u64, u64)>,
}

impl Out {
    pub(super) fn scale120(&self) -> u32 {
        self.scale120.unwrap_or(self.int_scale * SCALE_UNITS)
    }
}

pub(super) struct Wall {
    pub(super) registry: RegistryState,
    pub(super) outputs: OutputState,
    pub(super) compositor: CompositorState,
    pub(super) layer_shell: LayerShell,
    pub(super) fractional: Option<WpFractionalScaleManagerV1>,
    pub(super) viewporter: Option<WpViewporter>,
    pub(super) display: Display,
    pub(super) outs: Vec<Out>,
    /// Declared after `outs`: every presenter drops before the context whose device it uses.
    pub(super) contexts: Vec<GpuContext>,
    pub(super) filter: Option<String>,
    pub(super) interval: Option<Duration>,
    pub(super) backend: Backend,
    pub(super) fit: Fit,
    pub(super) sampling: TextureSampling,
    pub(super) canvas: (u32, u32),
    pub(super) stats: Stats,
    pub(super) failure: Option<String>,
    /// The user is idle (`ext-idle-notify-v1`): nothing is drawn.
    pub(super) idle: bool,
    /// Presentation due time to hand to the pass thread (set by the idle handler, applied by `event_loop`).
    pub(super) pending_due: Option<u64>,
    /// `service` skipped an output whose frame was already shown: wake the loop when a new one is published.
    pub(super) awaiting_frame: bool,
}

impl Drop for Wall {
    fn drop(&mut self) {
        // Drop every surface before any Out releases its renderer resources.
        for out in &mut self.outs {
            if let Some(presenter) = out.presenter.as_mut() {
                presenter.release_surface();
            }
        }
    }
}

impl Wall {
    /// Drops every presenter and GPU context. The layer surfaces keep the last committed buffer, so the compositor
    /// keeps showing the final frame; `service` builds a context and presenter again, uploading the scene afresh, on
    /// the first present after the pause. Presenters go first: they borrow their context's device.
    pub(super) fn release_gpu(&mut self) {
        for out in &mut self.outs {
            if let Some(mut presenter) = out.presenter.take() {
                presenter.release_surface();
            }
            out.shown = None;
            out.applied = (0, 0);
        }
        self.contexts.clear();
    }
}

impl Wall {
    /// Creates the layer surface for `output` when it is selected and has none yet.
    pub(super) fn add_output(&mut self, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        if self.outs.iter().any(|out| out.wl_output == output) {
            return;
        }
        let info = self.outputs.info(&output);
        let name = info.as_ref().and_then(|info| info.name.clone());
        let selected = match &name {
            Some(name) => output_selected(self.filter.as_deref(), name),
            None => self.filter.is_none(),
        };
        if !selected {
            return;
        }
        let name = name.unwrap_or_else(|| "(unnamed)".to_owned());
        let surface = self.compositor.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface.clone(),
            Layer::Background,
            Some("openosaka-wallpaper"),
            Some(&output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_size(0, 0);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        // Non-interactive: an empty input region lets every pointer event through.
        match Region::new(&self.compositor) {
            Ok(region) => layer.set_input_region(Some(region.wl_region())),
            Err(error) => {
                self.failure.get_or_insert(format!("creating empty input region: {error}"));
                return;
            }
        }
        let (fractional, viewport) = match (&self.fractional, &self.viewporter) {
            (Some(manager), Some(viewporter)) => (
                Some(manager.get_fractional_scale(&surface, qh, surface.clone())),
                Some(viewporter.get_viewport(&surface, qh, ())),
            ),
            _ => (None, None),
        };
        layer.commit();
        let int_scale = info.map_or(1, |info| info.scale_factor.max(1)) as u32;
        self.outs.push(Out {
            presenter: None,
            context: 0,
            wl_output: output,
            name,
            layer,
            _fractional: fractional,
            viewport,
            logical: (0, 0),
            scale120: None,
            int_scale,
            configured: false,
            ready: true,
            frame_pending: false,
            retry_at: None,
            applied: (0, 0),
            pacer: Pacer::new(self.interval),
            shown: None,
        });
    }

    pub(super) fn out_for(&mut self, surface: &wl_surface::WlSurface) -> Option<&mut Out> {
        self.outs.iter_mut().find(|out| out.layer.wl_surface() == surface)
    }

    /// Presents every output that is ready and due; returns the earliest future deadline.
    pub(super) fn service(
        &mut self,
        qh: &QueueHandle<Self>,
        assets: &SceneAssets,
        frame: &Frame<'_>,
    ) -> Result<Option<Instant>, String> {
        let now = Instant::now();
        let mut deadline: Option<Instant> = None;
        self.awaiting_frame = false;
        if self.idle {
            return Ok(None);
        }
        let key = (frame.scene.producer_id, frame.scene.revision);
        for out in &mut self.outs {
            if !out.configured || !out.ready {
                continue;
            }
            let wait = [out.pacer.wait_until(now), out.retry_at.filter(|at| *at > now)].into_iter().flatten().max();
            if let Some(at) = wait {
                deadline = Some(deadline.map_or(at, |d| d.min(at)));
                continue;
            }
            let physical = physical_size(out.logical, out.scale120());
            if physical.0 == 0 || physical.1 == 0 {
                continue;
            }
            // Nothing changed since the last present: no draw and no frame callback until a new frame arrives.
            if out.shown == Some(key) && physical == out.applied {
                self.awaiting_frame = true;
                continue;
            }
            // Scale: the buffer is the physical size; the compositor maps it to the logical size.
            if physical != out.applied {
                match &out.viewport {
                    Some(viewport) if out.scale120.is_some() => {
                        viewport.set_destination(out.logical.0 as i32, out.logical.1 as i32)
                    }
                    _ => {
                        let _ = out.layer.set_buffer_scale(out.int_scale);
                    }
                }
            }
            let rebuilt_from = out.presenter.is_none().then(Instant::now);
            if out.presenter.is_none() {
                let surface = Arc::new(Surface::new(out.layer.wl_surface().clone(), self.display.clone()));
                // Reuse the first context whose adapter can present to this surface: textures and geometry are
                // uploaded once per context, not once per output.
                let mut attached = None;
                for (index, context) in self.contexts.iter().enumerate() {
                    let presenter = context
                        .attach(Arc::clone(&surface), physical, self.canvas, self.fit)
                        .map_err(|error| format!("{}: attaching to GPU context {index}: {error}", out.name))?;
                    if let Some(presenter) = presenter {
                        attached = Some((index, presenter));
                        break;
                    }
                }
                let (index, mut presenter, shared) = match attached {
                    Some((index, presenter)) => (index, presenter, true),
                    None => {
                        let (context, presenter) = GpuContext::new(
                            surface,
                            self.display.clone(),
                            physical,
                            self.canvas,
                            self.fit,
                            self.backend,
                            GpuProfile::Wallpaper,
                            self.sampling,
                        )
                        .map_err(|error| format!("{}: initializing renderer: {error}", out.name))?;
                        self.contexts.push(context);
                        (self.contexts.len() - 1, presenter, false)
                    }
                };
                presenter
                    .set_present_mode(PresentModeRequest::Vsync)
                    .map_err(|error| format!("{}: setting present mode: {error}", out.name))?;
                let context = &self.contexts[index];
                println!(
                    "output {}: {}x{} physical (logical {}x{}, scale {:.3}{}), fit {:?}, scene {:?}, canvas region {:?}, canvas {}x{}, renderer {:?} on {}",
                    out.name,
                    physical.0,
                    physical.1,
                    out.logical.0,
                    out.logical.1,
                    f64::from(out.scale120()) / f64::from(SCALE_UNITS),
                    if out.scale120.is_some() { " fractional" } else { " integer" },
                    self.fit,
                    scene_layout(self.canvas, physical, self.fit),
                    canvas_region(self.canvas, physical, self.fit),
                    self.canvas.0,
                    self.canvas.1,
                    context.backend(),
                    context.device_name(),
                );
                println!("output {}: {} GPU context {index}", out.name, if shared { "shared" } else { "new" });
                out.presenter = Some(presenter);
                out.context = index;
            } else if physical != out.applied
                && let Some(presenter) = &mut out.presenter
            {
                presenter
                    .resize(physical.0, physical.1)
                    .map_err(|error| format!("{}: resizing renderer: {error}", out.name))?;
            }
            out.applied = physical;
            let Some(presenter) = &mut out.presenter else { continue };
            // The callback is requested before the draw's commit, so it fires for this frame.
            let wl_surface = out.layer.wl_surface();
            if !out.frame_pending {
                wl_surface.frame(qh, wl_surface.clone());
                out.frame_pending = true;
            }
            let context = &mut self.contexts[out.context];
            let mut drawn = context
                .draw(presenter, assets, &frame.scene, None)
                .map_err(|error| format!("{}: drawing frame: {error}", out.name))?;
            if drawn.skipped_outdated {
                drawn = context
                    .draw(presenter, assets, &frame.scene, None)
                    .map_err(|error| format!("{}: drawing frame: {error}", out.name))?;
            }
            if drawn.presented {
                if let Some(started) = rebuilt_from {
                    println!(
                        "output {}: GPU context built and first frame presented in {:?}",
                        out.name,
                        started.elapsed()
                    );
                }
                out.ready = false;
                out.retry_at = None;
                out.shown = Some(key);
                out.pacer.presented(Instant::now());
                self.stats.present();
            } else if drawn.submitted && !(drawn.skipped_occluded || drawn.skipped_timeout) {
                return Err(format!("{}: renderer submitted a frame that was not presented", out.name));
            } else {
                // Nothing was committed, so no callback will come: try again shortly.
                let at = Instant::now() + RETRY;
                out.retry_at = Some(at);
                deadline = Some(deadline.map_or(at, |d| d.min(at)));
            }
        }
        Ok(deadline)
    }
}

#[cfg(test)]
mod tests {
    use super::physical_size;

    #[test]
    fn physical_size_rounds_like_the_protocol() {
        assert_eq!(physical_size((1920, 1080), 120), (1920, 1080));
        assert_eq!(physical_size((1920, 1080), 180), (2880, 1620));
        assert_eq!(physical_size((1366, 768), 150), (1708, 960));
        assert_eq!(physical_size((0, 0), 240), (0, 0));
    }
}
