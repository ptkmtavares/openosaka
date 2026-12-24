//! Other applications' windows as the window manager publishes them (EWMH): the client list, the active window, each
//! window's state and desktop. A thread sleeps on its own connection and wakes the event loop when one of them changes.

use std::{sync::Arc, thread};

use x11rb::{
    atom_manager,
    connection::Connection,
    protocol::{
        Event,
        xproto::{Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, Window},
    },
    rust_connection::RustConnection,
};

use super::{monitors::Monitor, monitors::Notice};
use crate::backend::winit_loop::Proxy;
use crate::presentation::pause::Windows;

atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST,
        _NET_ACTIVE_WINDOW,
        _NET_CURRENT_DESKTOP,
        _NET_WM_DESKTOP,
        _NET_WM_STATE,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_STATE_MAXIMIZED_VERT,
        _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_HIDDEN,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_WINDOW_TYPE_DOCK,
    }
}

/// `_NET_WM_DESKTOP` of a window shown on every desktop.
const ALL_DESKTOPS: u32 = 0xFFFF_FFFF;

/// The most atoms or windows read from one property, in 32-bit units.
const PROPERTY_UNITS: u32 = 4096;

/// What one window says about itself.
#[derive(Clone, Copy, Debug, Default)]
struct Client {
    /// The centre of the window in root coordinates.
    centre: (i32, i32),
    focused: bool,
    maximized: bool,
    fullscreen: bool,
}

/// A connection to the X server that reads the applications' windows.
pub(super) struct Clients {
    connection: RustConnection,
    root: Window,
    atoms: Atoms,
}

impl Clients {
    /// Connects to `$DISPLAY` and asks for the root window's property changes.
    pub(super) fn connect() -> Result<Self, String> {
        let (connection, screen) =
            RustConnection::connect(None).map_err(|error| format!("connecting to the X server: {error}"))?;
        let root = connection
            .setup()
            .roots
            .get(screen)
            .map(|screen| screen.root)
            .ok_or_else(|| "the X server reports no screen".to_owned())?;
        let atoms = Atoms::new(&connection)
            .map_err(|error| format!("naming the window properties: {error}"))?
            .reply()
            .map_err(|error| format!("naming the window properties: {error}"))?;
        connection
            .change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE))
            .map_err(|error| format!("watching the root window: {error}"))?
            .check()
            .map_err(|error| format!("watching the root window: {error}"))?;
        Ok(Self { connection, root, atoms })
    }

    /// Wakes the event loop of `proxy` when a window appears, goes, moves or changes state. The thread ends with the
    /// connection or the event loop.
    pub(super) fn follow(self: &Arc<Self>, proxy: Proxy<Notice>) -> Result<(), String> {
        let clients = Arc::clone(self);
        thread::Builder::new()
            .name("openosaka-windows".to_owned())
            .spawn(move || {
                while let Ok(event) = clients.connection.wait_for_event() {
                    if clients.matters(&event) && !proxy.notice(Notice::Windows) {
                        break;
                    }
                }
            })
            .map(drop)
            .map_err(|error| format!("starting the window thread: {error}"))
    }

    /// Whether `event` can change what `read` answers. Titles and icons change all the time and do not.
    fn matters(&self, event: &Event) -> bool {
        match event {
            Event::PropertyNotify(change) => {
                let atoms = &self.atoms;
                [
                    atoms._NET_CLIENT_LIST,
                    atoms._NET_ACTIVE_WINDOW,
                    atoms._NET_CURRENT_DESKTOP,
                    atoms._NET_WM_DESKTOP,
                    atoms._NET_WM_STATE,
                ]
                .contains(&change.atom)
            }
            Event::ConfigureNotify(_) | Event::MapNotify(_) | Event::UnmapNotify(_) => true,
            _ => false,
        }
    }

    /// Writes into `windows` what the applications' windows do on each of `monitors`. A window manager without the
    /// client list leaves every monitor free.
    pub(super) fn read(&self, monitors: &[Monitor], windows: &mut Vec<Windows>) {
        windows.clear();
        windows.resize(monitors.len(), Windows::default());
        let active = self.values(self.root, self.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW).first().copied();
        let desktop = self.values(self.root, self.atoms._NET_CURRENT_DESKTOP, AtomEnum::CARDINAL).first().copied();
        for window in self.values(self.root, self.atoms._NET_CLIENT_LIST, AtomEnum::WINDOW) {
            let Some(client) = self.client(window, active, desktop) else { continue };
            let Some(index) = monitors.iter().position(|monitor| holds(monitor, client.centre)) else { continue };
            windows[index] = windows[index].merge(Windows {
                focused: client.focused,
                maximized: client.maximized,
                fullscreen: client.fullscreen,
            });
        }
    }

    /// `window`, when it is an application's window shown on the current desktop. One that vanished meanwhile is none.
    fn client(&self, window: Window, active: Option<u32>, desktop: Option<u32>) -> Option<Client> {
        // Its own changes wake the thread from now on; asking again is harmless.
        let watch =
            ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY);
        self.connection.change_window_attributes(window, &watch).ok()?.ignore_error();
        let kinds = self.values(window, self.atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM);
        if kinds.contains(&self.atoms._NET_WM_WINDOW_TYPE_DESKTOP)
            || kinds.contains(&self.atoms._NET_WM_WINDOW_TYPE_DOCK)
        {
            return None;
        }
        let state = self.values(window, self.atoms._NET_WM_STATE, AtomEnum::ATOM);
        let has = |atom: Atom| state.contains(&atom);
        if has(self.atoms._NET_WM_STATE_HIDDEN) {
            return None;
        }
        let on = self.values(window, self.atoms._NET_WM_DESKTOP, AtomEnum::CARDINAL).first().copied();
        if on.zip(desktop).is_some_and(|(on, current)| on != current && on != ALL_DESKTOPS) {
            return None;
        }
        let size = self.connection.get_geometry(window).ok()?.reply().ok()?;
        let origin = self.connection.translate_coordinates(window, self.root, 0, 0).ok()?.reply().ok()?;
        let fullscreen = has(self.atoms._NET_WM_STATE_FULLSCREEN);
        Some(Client {
            centre: (
                i32::from(origin.dst_x) + i32::from(size.width) / 2,
                i32::from(origin.dst_y) + i32::from(size.height) / 2,
            ),
            focused: active == Some(window),
            maximized: !fullscreen
                && has(self.atoms._NET_WM_STATE_MAXIMIZED_VERT)
                && has(self.atoms._NET_WM_STATE_MAXIMIZED_HORZ),
            fullscreen,
        })
    }

    /// The 32-bit values of a property; empty when the window or the property is not there.
    fn values(&self, window: Window, property: Atom, kind: AtomEnum) -> Vec<u32> {
        self.connection
            .get_property(false, window, property, kind, 0, PROPERTY_UNITS)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .and_then(|reply| reply.value32().map(Iterator::collect))
            .unwrap_or_default()
    }
}

/// Whether the point of root coordinates lies on `monitor`.
fn holds(monitor: &Monitor, (x, y): (i32, i32)) -> bool {
    let within = |at: i32, start: i32, length: u32| at >= start && at < start.saturating_add_unsigned(length);
    within(x, monitor.position.x, monitor.size.width) && within(y, monitor.position.y, monitor.size.height)
}
