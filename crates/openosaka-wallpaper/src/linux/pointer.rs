//! The Wayland pointer: `wl_seat` events on layer surfaces feed `openosaka_input::Mouse` when the control bindings use it.
//! In that case the surfaces keep their default input region. The compositor gives a background surface pointer events
//! only where nothing is above it, which is the visible desktop. The first seat with a pointer is followed.

use std::sync::Arc;

use openosaka_config::{ControlSettings, Fit, MouseButton};
use openosaka_runtime::CameraPointer;
use smithay_client_toolkit::{
    compositor::SurfaceData,
    delegate_pointer, delegate_seat,
    reexports::client::{
        Connection, QueueHandle, delegate_noop,
        globals::GlobalList,
        protocol::{wl_pointer, wl_seat, wl_shm},
    },
    seat::{
        Capability, SeatHandler, SeatState,
        pointer::{CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer},
    },
    shell::WaylandSurface,
};

use super::wall::{SCALE_UNITS, Wall, physical_size};
use openosaka_input::{Mouse, Spot};

/// `wl_pointer.button` carries Linux evdev codes; these are `BTN_LEFT`, `BTN_RIGHT` and `BTN_MIDDLE` of
/// `linux/input-event-codes.h`.
const BTN_LEFT: u32 = 0x110;
/// See [`BTN_LEFT`].
const BTN_RIGHT: u32 = 0x111;
/// See [`BTN_LEFT`].
const BTN_MIDDLE: u32 = 0x112;

/// The button an evdev code is; other buttons are no binding's.
fn button_of(code: u32) -> Option<MouseButton> {
    match code {
        BTN_LEFT => Some(MouseButton::Left),
        BTN_RIGHT => Some(MouseButton::Right),
        BTN_MIDDLE => Some(MouseButton::Middle),
        _ => None,
    }
}

/// What following the pointer needs besides the seat state `Wall` always holds.
pub(super) struct Pointing {
    /// Reads the cursor theme when the compositor has no cursor-shape protocol.
    shm: wl_shm::WlShm,
    /// The seat and its pointer, if one is being followed.
    pointer: Option<(wl_seat::WlSeat, ThemedPointer)>,
    /// The cursor image could not be set: said once.
    cursor_warned: bool,
    pub(super) mouse: Mouse,
}

impl Pointing {
    /// `None`, with a warning, when the compositor lacks what the pointer needs.
    pub(super) fn bind(
        globals: &GlobalList,
        qh: &QueueHandle<Wall>,
        pointer: Arc<CameraPointer>,
        fit: Fit,
        controls: ControlSettings,
    ) -> Option<Self> {
        let shm = match globals.bind::<wl_shm::WlShm, _, _>(qh, 1..=1, ()) {
            Ok(shm) => shm,
            Err(error) => {
                openosaka_runtime::warning!(
                    "startup",
                    "wallpaper mouse: the compositor offers no wl_shm ({error}); the mouse stays off"
                );
                return None;
            }
        };
        Some(Self { shm, pointer: None, cursor_warned: false, mouse: Mouse::new(pointer, fit, controls) })
    }

    /// Whether a seat's pointer is being followed.
    pub(super) fn has_pointer(&self) -> bool {
        self.pointer.is_some()
    }
}

/// Remove the followed pointer only when its own seat goes away.
fn remove_owner<S: PartialEq, P>(pointer: &mut Option<(S, P)>, seat: &S) -> bool {
    if pointer.as_ref().is_some_and(|(owner, _)| owner == seat) {
        *pointer = None;
        true
    } else {
        false
    }
}

impl Wall {
    fn follow_pointer(&mut self, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        let Some(pointing) = self.pointing.as_mut().filter(|pointing| pointing.pointer.is_none()) else { return };
        let cursor = self.compositor.create_surface(qh);
        match self.seat.get_pointer_with_theme::<Wall, SurfaceData>(
            qh,
            &seat,
            &pointing.shm,
            cursor.clone(),
            ThemeSpec::System,
        ) {
            Ok(pointer) => pointing.pointer = Some((seat, pointer)),
            Err(error) => {
                cursor.destroy();
                openosaka_runtime::warning!("startup", "wallpaper mouse: cannot get the seat's pointer: {error}");
            }
        }
    }

    fn lose_pointer(&mut self, qh: &QueueHandle<Self>, seat: &wl_seat::WlSeat) {
        let Some(pointing) = self.pointing.as_mut() else { return };
        if !remove_owner(&mut pointing.pointer, seat) {
            return;
        }
        pointing.mouse.lost();
        // SCTK removes a seat from its list only after remove_seat returns.
        for candidate in self.seat.seats().filter(|candidate| candidate != seat) {
            if self.seat.info(&candidate).is_some_and(|info| info.has_pointer) {
                self.follow_pointer(qh, candidate);
                if self.pointing.as_ref().is_some_and(Pointing::has_pointer) {
                    break;
                }
            }
        }
    }
}

delegate_noop!(Wall: ignore wl_shm::WlShm);
delegate_seat!(Wall);
delegate_pointer!(Wall);

impl SeatHandler for Wall {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat
    }

    fn new_seat(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        if let Some(idle) = &mut self.idle {
            idle.add_seat(qh, seat);
            self.update_idle();
        }
    }

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            self.follow_pointer(qh, seat);
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            self.lose_pointer(qh, &seat);
        }
    }

    fn remove_seat(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        self.lose_pointer(qh, &seat);
        if let Some(idle) = &mut self.idle {
            idle.remove_seat(&seat);
            self.update_idle();
        }
    }
}

impl PointerHandler for Wall {
    fn pointer_frame(
        &mut self,
        conn: &Connection,
        _: &QueueHandle<Self>,
        pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        let Some(pointing) = self
            .pointing
            .as_mut()
            .filter(|pointing| pointing.pointer.as_ref().is_some_and(|(_, active)| active.pointer() == pointer))
        else {
            return;
        };
        for event in events {
            let Some((index, out)) =
                self.outs.iter().enumerate().find(|(_, out)| out.layer.wl_surface() == &event.surface)
            else {
                continue;
            };
            // Surface-local coordinates are logical; the canvas region is laid out in the presenter's physical pixels.
            let scale = f64::from(out.scale120()) / f64::from(SCALE_UNITS);
            let spot = Spot {
                output: index,
                surface: physical_size(out.logical, out.scale120()),
                position: (event.position.0 * scale, event.position.1 * scale),
            };
            match event.kind {
                PointerEventKind::Enter { .. } => {
                    // The cursor image is the client's to set on every enter, or the compositor may show none.
                    if let Some((_, pointer)) = &pointing.pointer
                        && let Err(error) = pointer.set_cursor(conn, CursorIcon::Default)
                        && !std::mem::replace(&mut pointing.cursor_warned, true)
                    {
                        openosaka_runtime::warning!("startup", "wallpaper mouse: cannot set the cursor image: {error}");
                    }
                    pointing.mouse.at(spot);
                }
                PointerEventKind::Leave { .. } => pointing.mouse.lost(),
                PointerEventKind::Motion { .. } => pointing.mouse.at(spot),
                PointerEventKind::Press { button, .. } => {
                    if let Some(button) = button_of(button) {
                        pointing.mouse.press(button, spot);
                    }
                }
                PointerEventKind::Release { button, .. } => {
                    if let Some(button) = button_of(button) {
                        pointing.mouse.release(button);
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    if vertical.discrete != 0 {
                        pointing.mouse.wheel(-f64::from(vertical.discrete));
                    } else {
                        pointing.mouse.scroll_pixels(-vertical.absolute);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removing_only_the_followed_seat_frees_the_pointer_for_another() {
        let mut pointer = Some((1, "first"));
        assert!(!remove_owner(&mut pointer, &2));
        assert_eq!(pointer, Some((1, "first")));
        assert!(remove_owner(&mut pointer, &1));
        assert_eq!(pointer, None);
        pointer = Some((2, "replacement"));
        assert!(!remove_owner(&mut pointer, &1));
        assert_eq!(pointer, Some((2, "replacement")));
    }
}
