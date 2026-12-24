//! User-idle pause through `ext-idle-notify-v1`: after `wallpaper.idle_pause_s` seconds without input the compositor
//! reports `idled`; the wallpaper then stops presenting and releases its GPU context and presenters (not on a software
//! adapter; the simulation keeps running) until `resumed`, when the next present rebuilds them. It is also how a locked
//! session pauses it: a client cannot observe another client's `ext-session-lock`, and a locked desktop is idle.

use smithay_client_toolkit::{
    reexports::{
        client::{Dispatch, QueueHandle, delegate_noop, globals::GlobalList, protocol::wl_seat::WlSeat},
        protocols::ext::idle_notify::v1::client::{
            ext_idle_notification_v1::{self, ExtIdleNotificationV1},
            ext_idle_notifier_v1::ExtIdleNotifierV1,
        },
    },
    seat::SeatState,
};

use super::handlers::{Seen, State};

struct SeatEntry<S, N> {
    seat: S,
    notification: N,
    idle: bool,
}

struct Seats<S, N>(Vec<SeatEntry<S, N>>);

impl<S: PartialEq, N> Seats<S, N> {
    fn add(&mut self, seat: S, notification: N) {
        self.0.push(SeatEntry { seat, notification, idle: false });
    }

    fn remove(&mut self, seat: &S) -> Option<N> {
        let index = self.0.iter().position(|entry| &entry.seat == seat)?;
        Some(self.0.swap_remove(index).notification)
    }

    fn set_idle(&mut self, seat: &S, idle: bool) {
        if let Some(entry) = self.0.iter_mut().find(|entry| &entry.seat == seat) {
            entry.idle = idle;
        }
    }

    fn all_idle(&self) -> bool {
        !self.0.is_empty() && self.0.iter().all(|entry| entry.idle)
    }
}

pub(super) struct Idle {
    notifier: ExtIdleNotifierV1,
    timeout_ms: u32,
    seats: Seats<WlSeat, ExtIdleNotificationV1>,
}

impl Idle {
    /// Registers idle notifications (`seconds` > 0) for every existing and future seat.
    pub(super) fn bind(
        globals: &GlobalList,
        qh: &QueueHandle<State>,
        seconds: u32,
        seat_state: &SeatState,
    ) -> Option<Self> {
        let Ok(notifier) = globals.bind::<ExtIdleNotifierV1, _, _>(qh, 1..=1, ()) else {
            openosaka_runtime::warning!(
                "startup",
                "wallpaper.idle_pause_s has no effect: compositor lacks ext_idle_notifier_v1"
            );
            return None;
        };
        let mut idle = Self { notifier, timeout_ms: seconds.saturating_mul(1000), seats: Seats(Vec::new()) };
        for seat in seat_state.seats() {
            idle.add_seat(qh, seat);
        }
        Some(idle)
    }

    pub(super) fn add_seat(&mut self, qh: &QueueHandle<State>, seat: WlSeat) {
        let notification = self.notifier.get_idle_notification(self.timeout_ms, &seat, qh, seat.clone());
        self.seats.add(seat, notification);
    }

    pub(super) fn remove_seat(&mut self, seat: &WlSeat) {
        if let Some(notification) = self.seats.remove(seat) {
            notification.destroy();
        }
    }

    /// Whether every seat reports the user idle.
    pub(super) fn all_idle(&self) -> bool {
        self.seats.all_idle()
    }
}

impl Dispatch<ExtIdleNotificationV1, WlSeat> for State {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        seat: &WlSeat,
        _: &smithay_client_toolkit::reexports::client::Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(idle) = &mut state.idle else { return };
        match event {
            ext_idle_notification_v1::Event::Idled => idle.seats.set_idle(seat, true),
            ext_idle_notification_v1::Event::Resumed => idle.seats.set_idle(seat, false),
            _ => return,
        }
        state.seen.push(Seen::Idle(idle.all_idle()));
    }
}

delegate_noop!(State: ExtIdleNotifierV1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_requires_all_current_seats() {
        let mut seats = Seats(Vec::new());
        assert!(!seats.all_idle());
        seats.add(1, ());
        seats.add(2, ());
        seats.set_idle(&1, true);
        assert!(!seats.all_idle());
        seats.set_idle(&2, true);
        assert!(seats.all_idle());
        seats.set_idle(&1, false);
        assert!(!seats.all_idle());
        assert_eq!(seats.remove(&1), Some(()));
        assert!(seats.all_idle());
        seats.add(3, ());
        assert!(!seats.all_idle());
        seats.set_idle(&3, true);
        assert!(seats.all_idle());
        assert_eq!(seats.remove(&2), Some(()));
        assert_eq!(seats.remove(&3), Some(()));
        assert!(!seats.all_idle());
        seats.set_idle(&3, true);
        assert!(!seats.all_idle());
    }
}
