//! User-idle pause through `ext-idle-notify-v1`: after `wallpaper.idle_pause_s` seconds without input the compositor
//! reports `idled`; the wallpaper then stops presenting and releases its GPU context and presenters (not on a software
//! adapter; the simulation keeps running) until `resumed`, when the next present rebuilds them. It is also how a locked
//! session pauses it: a client cannot observe another client's `ext-session-lock`, and a locked desktop is idle.

use smithay_client_toolkit::reexports::{
    client::{Dispatch, QueueHandle, delegate_noop, globals::GlobalList, protocol::wl_seat::WlSeat},
    protocols::ext::idle_notify::v1::client::{
        ext_idle_notification_v1::{self, ExtIdleNotificationV1},
        ext_idle_notifier_v1::ExtIdleNotifierV1,
    },
};

use super::Wall;

/// Registers the idle notification (`seconds` > 0). Prints once and continues when the compositor lacks the protocol.
pub(super) fn bind(globals: &GlobalList, qh: &QueueHandle<Wall>, seconds: u32) {
    let notifier = globals.bind::<ExtIdleNotifierV1, _, _>(qh, 1..=1, ()).ok();
    let seat = globals.bind::<WlSeat, _, _>(qh, 1..=7, ()).ok();
    match (notifier, seat) {
        (Some(notifier), Some(seat)) => {
            // The notification object lives as long as the connection; the compositor sends its events to `Wall`.
            notifier.get_idle_notification(seconds.saturating_mul(1000), &seat, qh, ());
        }
        _ => println!("idle pause unavailable: compositor lacks ext_idle_notifier_v1"),
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for Wall {
    fn event(
        wall: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &(),
        _: &smithay_client_toolkit::reexports::client::Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_idle_notification_v1::Event::Idled => {
                wall.throttle.conditions.idle = true;
                wall.update_pause();
            }
            ext_idle_notification_v1::Event::Resumed => {
                wall.throttle.conditions.idle = false;
                wall.update_pause();
            }
            _ => {}
        }
    }
}

delegate_noop!(Wall: ExtIdleNotifierV1);
delegate_noop!(Wall: ignore WlSeat);
