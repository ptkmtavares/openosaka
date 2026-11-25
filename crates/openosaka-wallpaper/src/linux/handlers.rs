//! Wayland protocol handlers for `Wall`.

use super::{
    CompositorHandler, Connection, Dispatch, Instant, LayerShellHandler, LayerSurface, LayerSurfaceConfigure,
    OutputHandler, OutputState, ProvidesRegistryState, QueueHandle, RegistryState, SeatState, Wall,
    WpFractionalScaleManagerV1, WpFractionalScaleV1, WpViewport, WpViewporter, delegate_compositor, delegate_layer,
    delegate_noop, delegate_output, delegate_registry, registry_handlers, wl_output, wl_surface,
    wp_fractional_scale_v1,
};

impl CompositorHandler for Wall {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        factor: i32,
    ) {
        if let Some(out) = self.out_for(surface) {
            out.int_scale = factor.max(1) as u32;
            out.ready = true;
        }
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _: u32) {
        if let Some(out) = self.out_for(surface) {
            out.ready = true;
            out.cover.answered(Instant::now());
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for Wall {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.add_output(qh, output);
    }

    fn update_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        // The name can arrive after the first `done`; a scale change reaches the layer surface
        // through the surface callbacks.
        self.add_output(qh, output);
    }

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        if let Some(position) = self.outs.iter().position(|out| out.wl_output == output) {
            println!("output {} removed", self.outs[position].name);
            self.outs.remove(position);
            if let Some(pointing) = self.pointing.as_mut() {
                pointing.mouse.lost();
            }
        }
    }
}

impl LayerShellHandler for Wall {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if let Some(position) = self.outs.iter().position(|out| &out.layer == layer) {
            println!("output {}: layer surface closed by the compositor", self.outs[position].name);
            self.outs.remove(position);
            if let Some(pointing) = self.pointing.as_mut() {
                pointing.mouse.lost();
            }
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        let info = self.outs.iter().find(|out| &out.layer == layer).and_then(|out| self.outputs.info(&out.wl_output));
        let fallback =
            info.and_then(|info| info.logical_size).map_or((0, 0), |(w, h)| (w.max(0) as u32, h.max(0) as u32));
        if let Some(out) = self.outs.iter_mut().find(|out| &out.layer == layer) {
            let (w, h) = configure.new_size;
            out.logical = (if w == 0 { fallback.0 } else { w }, if h == 0 { fallback.1 } else { h });
            out.configured = true;
            out.shown = None;
            out.ready = true;
            out.cover.cancel();
        }
    }
}

impl Dispatch<WpFractionalScaleV1, wl_surface::WlSurface> for Wall {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        surface: &wl_surface::WlSurface,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event
            && let Some(out) = state.out_for(surface)
        {
            out.scale120 = Some(scale);
            out.ready = true;
        }
    }
}

delegate_noop!(Wall: WpFractionalScaleManagerV1);
delegate_noop!(Wall: WpViewporter);
delegate_noop!(Wall: WpViewport);
delegate_compositor!(Wall);
delegate_output!(Wall);
delegate_layer!(Wall);
delegate_registry!(Wall);

impl ProvidesRegistryState for Wall {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}
