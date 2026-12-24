//! raw-window-handle targets for a Wayland surface, so `openosaka_render::Presenter` can present to a
//! layer-shell `wl_surface` (the renderer only reads the raw handles).
use std::{ffi::c_void, fmt, ptr::NonNull};

use openosaka_render::rwh::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    WaylandDisplayHandle, WaylandWindowHandle, WindowHandle,
};
use smithay_client_toolkit::reexports::client::{Connection, Proxy, protocol::wl_surface::WlSurface};
use wayland_backend::client::ObjectId;

/// The connection's `wl_display*`; the [`Connection`] clone keeps it alive.
#[derive(Clone)]
pub(super) struct Display {
    ptr: NonNull<c_void>,
    _connection: Connection,
}

impl fmt::Debug for Display {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Display({:p})", self.ptr)
    }
}

// SAFETY: `ptr` is the system libwayland `wl_display*` (the `client_system` backend), which
// libwayland documents as thread-safe, and it stays valid while `_connection` (an `Arc`
// inside) lives. The wrapper only hands the pointer out as a raw handle and never dereferences it.
unsafe impl Send for Display {}
// SAFETY: as for `Send`: libwayland's `wl_display` is thread-safe and `&Display` only copies the raw pointer out.
unsafe impl Sync for Display {}

impl Display {
    pub(super) fn new(connection: &Connection) -> Result<Self, &'static str> {
        let ptr = NonNull::new(connection.backend().display_ptr().cast::<c_void>())
            .ok_or("wayland backend has no libwayland wl_display (client_system backend required)")?;
        Ok(Self { ptr, _connection: connection.clone() })
    }
}

impl HasDisplayHandle for Display {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: `ptr` is a live `wl_display*` for as long as `self`.
        Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::Wayland(WaylandDisplayHandle::new(self.ptr))) })
    }
}

/// A `wl_surface` proxy plus its display. Holding the proxy keeps the `wl_proxy*` valid, so the
/// raw window handle stays valid for the life of the wrapper.
#[derive(Debug)]
pub(super) struct Surface {
    proxy: WlSurface,
    display: Display,
}

impl Surface {
    pub(super) fn new(proxy: WlSurface, display: Display) -> Self {
        Self { proxy, display }
    }
}

impl HasWindowHandle for Surface {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let id: ObjectId = self.proxy.id();
        let ptr = NonNull::new(id.as_ptr().cast::<c_void>()).ok_or(HandleError::Unavailable)?;
        // SAFETY: `ptr` is the `wl_proxy*` of `self.proxy`, alive for as long as `self`.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Wayland(WaylandWindowHandle::new(ptr))) })
    }
}

impl HasDisplayHandle for Surface {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.display.display_handle()
    }
}
