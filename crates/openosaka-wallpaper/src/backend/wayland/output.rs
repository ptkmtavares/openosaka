//! One Wayland output: its background layer surface, the scale the buffer is mapped with and the frame callbacks that
//! pace it and tell whether it is shown.

use std::{sync::Arc, time::Instant};

use openosaka_input::Spot;
use smithay_client_toolkit::{
    compositor::Region,
    output::OutputInfo,
    reexports::{
        client::{Proxy, QueueHandle, protocol::wl_output::WlOutput},
        protocols::wp::{
            fractional_scale::v1::client::wp_fractional_scale_v1::WpFractionalScaleV1,
            viewporter::client::wp_viewport::WpViewport,
        },
    },
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerSurface},
    },
};

use super::{
    cover::Cover,
    handlers::State,
    surface::{Display, Surface},
};
use crate::presentation::Native;

/// Fractional-scale units per logical pixel: the `wp_fractional_scale` numerator is over 120.
const SCALE_UNITS: u32 = 120;

/// The surface mapping of a buffer: the logical size, the fractional scale and the integer scale.
type Mapping = ((u32, u32), Option<u32>, u32);

/// Size in physical pixels of a `logical` layer surface at the given scale. `scale120` is the fractional-scale numerator
/// over 120 (`round(logical * scale / 120)` as in the protocol).
fn physical_size(logical: (u32, u32), scale120: u32) -> (u32, u32) {
    let scale = |v: u32| {
        let pixels = (u64::from(v) * u64::from(scale120) + u64::from(SCALE_UNITS / 2)) / u64::from(SCALE_UNITS);
        u32::try_from(pixels).unwrap_or(u32::MAX)
    };
    (scale(logical.0), scale(logical.1))
}

/// The protocol starts each surface at scale 1, even when the scale request is unavailable.
fn needs_buffer_scale(previous: Option<u32>, requested: u32) -> bool {
    previous.unwrap_or(1) != requested
}

/// Surfaces before version 3 cannot change the protocol's default buffer scale of one.
fn buffer_scale(version: u32, requested: u32) -> u32 {
    if version < 3 { 1 } else { requested }
}

pub(super) struct Output {
    pub(super) wl_output: WlOutput,
    pub(super) layer: LayerSurface,
    /// Kept alive so preferred-scale events keep coming.
    fractional: Option<WpFractionalScaleV1>,
    viewport: Option<WpViewport>,
    /// Surface size from the last configure (surface-local units).
    logical: (u32, u32),
    /// `wp_fractional_scale` preferred scale in 120ths; `None` = integer scale.
    pub(super) scale120: Option<u32>,
    pub(super) int_scale: u32,
    configured: bool,
    /// A frame callback arrived (or nothing was drawn yet): the next present may happen.
    pub(super) ready: bool,
    /// The wait for this output's frame callback and what its length says about whether the surface is shown. Never
    /// request a second callback before the outstanding one fires.
    pub(super) cover: Cover,
    /// The mapping last applied to the surface, which outlives the presenters.
    mapping: Option<Mapping>,
    display: Display,
    qh: QueueHandle<State>,
}

impl Output {
    /// Creates the background layer surface of `wl_output`.
    pub(super) fn new(
        state: &State,
        qh: &QueueHandle<State>,
        display: Display,
        wl_output: WlOutput,
        info: Option<&OutputInfo>,
    ) -> Result<Self, String> {
        let surface = state.compositor.create_surface(qh);
        let layer = state.layer_shell.create_layer_surface(
            qh,
            surface.clone(),
            Layer::Background,
            Some("openosaka-wallpaper"),
            Some(&wl_output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_size(0, 0);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        // Without the mouse the surface is non-interactive: an empty input region lets every pointer event through.
        if state.pointing.is_none() {
            let region =
                Region::new(&state.compositor).map_err(|error| format!("creating empty input region: {error}"))?;
            layer.set_input_region(Some(region.wl_region()));
        }
        let (fractional, viewport) = match (&state.fractional, &state.viewporter) {
            (Some(manager), Some(viewporter)) => (
                Some(manager.get_fractional_scale(&surface, qh, surface.clone())),
                Some(viewporter.get_viewport(&surface, qh, ())),
            ),
            _ => (None, None),
        };
        layer.commit();
        Ok(Self {
            wl_output,
            layer,
            fractional,
            viewport,
            logical: (0, 0),
            scale120: None,
            int_scale: info.map_or(1, |info| info.scale_factor.max(1)) as u32,
            configured: false,
            ready: true,
            cover: Cover::new(),
            mapping: None,
            display,
            qh: qh.clone(),
        })
    }

    /// Takes the size of a configure; `fallback` fills a dimension the compositor left open.
    pub(super) fn configure(&mut self, (width, height): (u32, u32), fallback: (u32, u32)) {
        self.logical = (if width == 0 { fallback.0 } else { width }, if height == 0 { fallback.1 } else { height });
        self.configured = true;
        self.cover.cancel();
    }

    fn scale120(&self) -> u32 {
        self.scale120.unwrap_or_else(|| {
            buffer_scale(self.layer.wl_surface().version(), self.int_scale).saturating_mul(SCALE_UNITS)
        })
    }

    /// Where a surface-local `position` of the output at `index` is in its buffer: surface coordinates are logical,
    /// the canvas region is laid out in physical pixels.
    pub(super) fn spot(&self, index: usize, position: (f64, f64)) -> Spot {
        let scale = f64::from(self.scale120()) / f64::from(SCALE_UNITS);
        Spot {
            output: index,
            surface: physical_size(self.logical, self.scale120()),
            position: (position.0 * scale, position.1 * scale),
        }
    }

    /// Asks the compositor to say when it next shows the surface; the request travels with the next commit.
    fn request_frame(&mut self) {
        let surface = self.layer.wl_surface();
        surface.frame(&self.qh, surface.clone());
        self.cover.requested(Instant::now());
    }
}

impl Native for Output {
    type Surface = Surface;
    type Display = Display;

    fn surface(&self) -> Option<(Arc<Surface>, Display)> {
        let surface = Surface::new(self.layer.wl_surface().clone(), self.display.clone());
        Some((Arc::new(surface), self.display.clone()))
    }

    fn size(&self) -> (u32, u32) {
        if self.configured { physical_size(self.logical, self.scale120()) } else { (0, 0) }
    }

    fn covered(&self) -> bool {
        self.cover.covered()
    }

    fn detail(&self) -> String {
        format!(
            " physical (logical {}x{}, scale {:.3}{})",
            self.logical.0,
            self.logical.1,
            f64::from(self.scale120()) / f64::from(SCALE_UNITS),
            if self.scale120.is_some() { " fractional" } else { " integer" },
        )
    }

    fn ready(&self) -> bool {
        self.ready
    }

    /// An empty commit draws nothing and takes no swapchain image; the compositor answers it promptly once it shows the
    /// surface again (`Cover::answered`).
    fn probe(&mut self) {
        if !self.cover.pending() {
            self.request_frame();
            self.layer.commit();
        }
    }

    /// Maps the buffer of physical pixels onto the logical size and asks for the frame callback of this present.
    fn prepare_commit(&mut self, output: &str) -> Result<(), String> {
        let mapping = (self.logical, self.scale120, self.int_scale);
        if self.mapping != Some(mapping) {
            let version = self.layer.wl_surface().version();
            let integer = buffer_scale(version, self.int_scale);
            let previous = self.mapping.map(
                |(_, fractional, integer)| {
                    if fractional.is_some() { 1 } else { buffer_scale(version, integer) }
                },
            );
            if self.scale120.is_none() && integer != self.int_scale {
                openosaka_runtime::warning!(
                    "startup",
                    "output {output}: compositor cannot set buffer scale; using logical resolution"
                );
            }
            match &self.viewport {
                Some(viewport) if self.scale120.is_some() => {
                    if needs_buffer_scale(previous, 1) {
                        self.layer.set_buffer_scale(1).map_err(|error| format!("resetting buffer scale: {error:?}"))?;
                    }
                    let too_large = |_| "logical size exceeds the Wayland viewport limit".to_owned();
                    let width = i32::try_from(self.logical.0).map_err(too_large)?;
                    let height = i32::try_from(self.logical.1).map_err(too_large)?;
                    viewport.set_destination(width, height);
                }
                _ if needs_buffer_scale(previous, integer) => {
                    self.layer.set_buffer_scale(integer).map_err(|error| format!("setting buffer scale: {error:?}"))?;
                }
                _ => {}
            }
            self.mapping = Some(mapping);
        }
        if !self.cover.pending() {
            self.request_frame();
        }
        Ok(())
    }

    fn presented(&mut self) {
        self.ready = false;
    }

    fn redraw(&mut self) {
        self.ready = true;
    }

    fn tick(&mut self, now: Instant) -> Option<Instant> {
        self.cover.tick(now)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // The protocol objects that depend on the surface go before it; the presenter is already gone.
        if let Some(viewport) = self.viewport.take() {
            viewport.destroy();
        }
        if let Some(fractional) = self.fractional.take() {
            fractional.destroy();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_size_rounds_like_the_protocol() {
        assert_eq!(physical_size((1920, 1080), 120), (1920, 1080));
        assert_eq!(physical_size((1920, 1080), 180), (2880, 1620));
        assert_eq!(physical_size((1366, 768), 150), (1708, 960));
        assert_eq!(physical_size((40_000_000, 1), 120), (40_000_000, 1));
        assert_eq!(physical_size((u32::MAX, 1), 240), (u32::MAX, 2));
        assert_eq!(physical_size((0, 0), 240), (0, 0));
    }

    #[test]
    fn old_surfaces_use_logical_pixels_when_integer_scaling_is_unavailable() {
        for (version, expected) in [(1, (800, 600)), (2, (800, 600)), (3, (1600, 1200))] {
            let scale = buffer_scale(version, 2);
            assert_eq!(physical_size((800, 600), scale * SCALE_UNITS), expected, "surface version {version}");
        }
    }

    #[test]
    fn buffer_scale_requests_follow_surface_state() {
        assert!(!needs_buffer_scale(None, 1));
        assert!(needs_buffer_scale(None, 2));
        assert!(needs_buffer_scale(Some(2), 1));
        assert!(!needs_buffer_scale(Some(2), 2));
    }
}
