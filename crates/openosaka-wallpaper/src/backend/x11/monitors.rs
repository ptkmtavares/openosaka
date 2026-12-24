//! The monitor layout from the X server's RandR extension, and its changes: a thread sleeps on the connection and wakes
//! the event loop, so nothing reads the layout while it stays the same.
//!
//! winit keeps a list of the monitors too, refreshed on the RandR events it handles, which are not all of them (it
//! reacted to none of the changes of a rootful Xwayland's output): the layout is read here, from the server, when a
//! notice arrives.

use std::{sync::Arc, thread};

use winit::dpi::{PhysicalPosition, PhysicalSize};
use x11rb::{
    CURRENT_TIME,
    connection::Connection,
    protocol::randr::{self, ConnectionExt as _, NotifyMask},
    rust_connection::RustConnection,
};

use crate::backend::winit_loop::Proxy;

/// RandR version asked for: 1.2 is the first with the CRTC and output requests and events.
const RANDR_VERSION: (u32, u32) = (1, 2);

/// A monitor and its rectangle in X11 screen pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Monitor {
    /// The RandR output name, e.g. `DP-1`.
    pub name: String,
    pub position: PhysicalPosition<i32>,
    pub size: PhysicalSize<u32>,
}

/// What the watching threads tell the event loop. One change makes several events, so the loop waits for them to settle
/// before it reads.
#[derive(Clone, Copy, Debug)]
pub(super) enum Notice {
    /// A monitor was plugged, unplugged, moved or resized.
    Monitors,
    /// The applications' windows changed (`super::clients`).
    Windows,
}

/// A connection to the X server that reads the monitors and tells when they change.
pub(super) struct Randr {
    connection: RustConnection,
    root: u32,
}

impl Randr {
    /// Connects to `$DISPLAY`, checks the RandR version and asks for the change events.
    pub(super) fn connect() -> Result<Self, String> {
        let (connection, screen) =
            RustConnection::connect(None).map_err(|error| format!("connecting to the X server: {error}"))?;
        let root = connection
            .setup()
            .roots
            .get(screen)
            .map(|screen| screen.root)
            .ok_or_else(|| "the X server reports no screen".to_owned())?;
        connection
            .randr_query_version(RANDR_VERSION.0, RANDR_VERSION.1)
            .map_err(|error| format!("asking for the RandR extension: {error}"))?
            .reply()
            .map_err(|error| format!("the RandR extension is not usable: {error}"))?;
        randr::select_input(
            &connection,
            root,
            NotifyMask::SCREEN_CHANGE | NotifyMask::CRTC_CHANGE | NotifyMask::OUTPUT_CHANGE,
        )
        .map_err(|error| format!("asking for monitor changes: {error}"))?
        .check()
        .map_err(|error| format!("asking for monitor changes: {error}"))?;
        Ok(Self { connection, root })
    }

    /// Wakes the event loop of `proxy` for each change event. The thread ends with the connection or the event loop.
    pub(super) fn follow(self: &Arc<Self>, proxy: Proxy<Notice>) -> Result<(), String> {
        let randr = Arc::clone(self);
        thread::Builder::new()
            .name("openosaka-randr".to_owned())
            .spawn(move || while randr.connection.wait_for_event().is_ok() && proxy.notice(Notice::Monitors) {})
            .map(drop)
            .map_err(|error| format!("starting the monitor thread: {error}"))
    }

    /// The monitors as the server has them now: one for each CRTC that shows something, named after its first output.
    pub(super) fn monitors(&self) -> Result<Vec<Monitor>, String> {
        let failed = |what: &str, error: &dyn std::fmt::Display| format!("reading the monitors ({what}): {error}");
        let resources = self
            .connection
            .randr_get_screen_resources_current(self.root)
            .map_err(|error| failed("resources", &error))?
            .reply()
            .map_err(|error| failed("resources", &error))?;
        let cookies = resources
            .crtcs
            .iter()
            .map(|&crtc| self.connection.randr_get_crtc_info(crtc, CURRENT_TIME))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| failed("CRTCs", &error))?;
        let mut monitors = Vec::with_capacity(cookies.len());
        for cookie in cookies {
            let crtc = cookie.reply().map_err(|error| failed("CRTC", &error))?;
            let Some(&output) = crtc.outputs.first() else { continue };
            if crtc.width == 0 || crtc.height == 0 {
                continue;
            }
            let info = self
                .connection
                .randr_get_output_info(output, CURRENT_TIME)
                .map_err(|error| failed("output", &error))?
                .reply()
                .map_err(|error| failed("output", &error))?;
            monitors.push(Monitor {
                name: String::from_utf8_lossy(&info.name).into_owned(),
                position: PhysicalPosition::new(i32::from(crtc.x), i32::from(crtc.y)),
                size: PhysicalSize::new(u32::from(crtc.width), u32::from(crtc.height)),
            });
        }
        Ok(monitors)
    }
}
