//! The Wayland globals and protocol handlers. A handler only records what the compositor said ([`Seen`]); the event
//! loop applies it to the presentation, which borrows the world and so cannot live in the `'static` state the
//! protocol bindings require.

use std::time::Instant;

use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_layer, delegate_output, delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{
        client::{
            Connection, Dispatch, QueueHandle, delegate_noop,
            protocol::{wl_output::Transform, wl_output::WlOutput, wl_surface::WlSurface},
        },
        protocols::wp::{
            fractional_scale::v1::client::{
                wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
                wp_fractional_scale_v1::{self, WpFractionalScaleV1},
            },
            viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
        },
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{SeatState, pointer::PointerEvent},
    shell::wlr_layer::{LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
};

use super::{idle::Idle, pointer::Pointing, toplevels::Toplevels};

/// What the compositor said since the loop last applied it, in the order it said it.
pub(super) enum Seen {
    /// An output appeared, or its name or geometry changed.
    Output(WlOutput),
    OutputGone(WlOutput),
    LayerClosed(LayerSurface),
    /// The surface size of a configure, `0` for a dimension the compositor leaves to the client.
    Configure(LayerSurface, (u32, u32)),
    BufferScale(WlSurface, u32),
    /// The preferred scale in 120ths.
    FractionalScale(WlSurface, u32),
    /// A frame callback fired at this time.
    FrameDone(WlSurface, Instant),
    Pointer(PointerEvent),
    /// The followed pointer's seat went away.
    PointerLost,
    /// Whether the user is idle on every seat.
    Idle(bool),
    /// The windows of the applications changed.
    Toplevels,
}

/// The Wayland side of the wallpaper: its globals and what they need between events.
pub(super) struct State {
    pub(super) registry: RegistryState,
    pub(super) outputs: OutputState,
    pub(super) compositor: CompositorState,
    pub(super) layer_shell: LayerShell,
    /// With `viewporter`, what fractional scaling needs; without both the integer output scale is used.
    pub(super) fractional: Option<WpFractionalScaleManagerV1>,
    pub(super) viewporter: Option<WpViewporter>,
    /// Every seat; only `pointing` asks any of them for a pointer.
    pub(super) seat: SeatState,
    pub(super) idle: Option<Idle>,
    /// The applications' windows, once a `wallpaper.on_*` window action asks for them.
    pub(super) toplevels: Option<Toplevels>,
    /// The pointer of one seat; `None` leaves every surface with an empty input region.
    pub(super) pointing: Option<Pointing>,
    pub(super) seen: Vec<Seen>,
}

impl CompositorHandler for State {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &WlSurface, factor: i32) {
        self.seen.push(Seen::BufferScale(surface.clone(), factor.max(1) as u32));
    }

    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: Transform) {}

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &WlSurface, _: u32) {
        self.seen.push(Seen::FrameDone(surface.clone(), Instant::now()));
    }

    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &WlOutput) {}

    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &WlOutput) {}
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: WlOutput) {
        self.seen.push(Seen::Output(output));
    }

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: WlOutput) {
        // The name can arrive after the first `done`; a scale change reaches the layer surface through the surface
        // callbacks.
        self.seen.push(Seen::Output(output));
    }

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: WlOutput) {
        self.seen.push(Seen::OutputGone(output));
    }
}

impl LayerShellHandler for State {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.seen.push(Seen::LayerClosed(layer.clone()));
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        self.seen.push(Seen::Configure(layer.clone(), configure.new_size));
    }
}

impl Dispatch<WpFractionalScaleV1, WlSurface> for State {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        surface: &WlSurface,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.seen.push(Seen::FractionalScale(surface.clone(), scale));
        }
    }
}

delegate_noop!(State: WpFractionalScaleManagerV1);
delegate_noop!(State: WpViewporter);
delegate_noop!(State: WpViewport);
delegate_compositor!(State);
delegate_output!(State);
delegate_layer!(State);
delegate_registry!(State);

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}
