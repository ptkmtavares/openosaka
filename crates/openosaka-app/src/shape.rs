//! `Window&Clip`: the window's bounding shape from the original clipper mask (`SetWindowRgn` in the original).
//! X11 uses the SHAPE extension; Windows uses `SetWindowRgn` (user32/gdi32 FFI). Wayland has no client-set window
//! shape: the window is made see-through outside the mask instead, and still takes input there. Other systems report an
//! explicit error instead of silently ignoring the mode.

use winit::window::Window;

/// How a window system cuts a window to a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shaping {
    /// The window system takes the shape ([`set`]).
    Native,
    /// The window stays a rectangle and the renderer leaves what is outside the shape transparent.
    #[cfg_attr(not(all(unix, not(target_os = "macos"))), expect(dead_code, reason = "only Wayland is see-through"))]
    SeeThrough,
}

/// How `window` can be cut, or `None` where it cannot.
pub(crate) fn shaping(window: &Window) -> Option<Shaping> {
    imp::shaping(window)
}

/// Makes only `rectangles` `(x, y, w, h)` (client coordinates) of the window visible; `None` restores the full rectangle.
pub(crate) fn set(window: &Window, rectangles: Option<&[(u32, u32, u32, u32)]>) -> Result<(), String> {
    imp::set(window, rectangles)
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use super::Shaping;
    use winit::window::Window;

    pub(super) fn shaping(window: &Window) -> Option<Shaping> {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Wayland(_) => Some(Shaping::SeeThrough),
            _ => window_id(window).is_ok().then_some(Shaping::Native),
        }
    }

    fn window_id(window: &Window) -> Result<u32, String> {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let handle = window.window_handle().map_err(|error| format!("window handle: {error}"))?;
        match handle.as_raw() {
            RawWindowHandle::Xlib(handle) => {
                u32::try_from(handle.window).map_err(|_| "X11 window id out of range".to_owned())
            }
            RawWindowHandle::Xcb(handle) => Ok(handle.window.get()),
            _ => Err("Window&Clip needs an X11 window".to_owned()),
        }
    }

    /// Kept across calls to avoid a full X handshake on resize; assumes the window belongs to `$DISPLAY`.
    static CONNECTION: std::sync::Mutex<Option<x11rb::rust_connection::RustConnection>> = std::sync::Mutex::new(None);

    /// `Err((true, _))` means the connection itself failed (worth one reconnect); `false` is a definitive failure.
    fn apply(
        conn: &x11rb::rust_connection::RustConnection,
        id: u32,
        list: Option<&[x11rb::protocol::xproto::Rectangle]>,
    ) -> Result<(), (bool, String)> {
        use x11rb::{
            connection::Connection,
            errors::ReplyError,
            protocol::{shape, xproto::ClipOrdering},
        };
        let cookie = match list {
            Some(list) => {
                shape::rectangles(conn, shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, id, 0, 0, list)
            }
            None => shape::mask(conn, shape::SO::SET, shape::SK::BOUNDING, id, 0, 0, x11rb::NONE),
        }
        .map_err(|error| (true, format!("sending the window shape: {error}")))?;
        cookie.check().map_err(|error| {
            let dropped = matches!(error, ReplyError::ConnectionError(_));
            (dropped, format!("the X server rejected the window shape: {error}"))
        })?;
        conn.flush().map_err(|error| (true, format!("flushing the window shape: {error}")))
    }

    pub(super) fn rectangle(
        (x, y, width, height): (u32, u32, u32, u32),
    ) -> Result<x11rb::protocol::xproto::Rectangle, String> {
        let out_of_range = || "clip rectangle out of range".to_owned();
        Ok(x11rb::protocol::xproto::Rectangle {
            x: i16::try_from(x).map_err(|_| out_of_range())?,
            y: i16::try_from(y).map_err(|_| out_of_range())?,
            width: u16::try_from(width).map_err(|_| out_of_range())?,
            height: u16::try_from(height).map_err(|_| out_of_range())?,
        })
    }

    pub(super) fn set(window: &Window, rectangles: Option<&[(u32, u32, u32, u32)]>) -> Result<(), String> {
        use x11rb::rust_connection::RustConnection;
        let id = window_id(window)?;
        let list = match rectangles {
            Some(rectangles) => Some(rectangles.iter().copied().map(rectangle).collect::<Result<Vec<_>, _>>()?),
            None => None,
        };
        let mut slot = CONNECTION.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            let reused = slot.is_some();
            if !reused {
                let (conn, _) =
                    RustConnection::connect(None).map_err(|error| format!("connecting to the X server: {error}"))?;
                *slot = Some(conn);
            }
            match apply(
                slot.as_ref().ok_or_else(|| "X connection missing after connect".to_owned())?,
                id,
                list.as_deref(),
            ) {
                Ok(()) => return Ok(()),
                Err((dropped, message)) => {
                    if dropped {
                        *slot = None;
                    }
                    if !(dropped && reused) {
                        return Err(message);
                    }
                }
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::Shaping;
    use std::ffi::c_void;
    use winit::window::Window;

    type Handle = *mut c_void;
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Point {
        x: i32,
        y: i32,
    }

    /// Region data type for rectangles (Win32 RGNDATAHEADER).
    const RDH_RECTANGLES: i32 = 1;
    /// Size of the Win32 RGNDATAHEADER in bytes.
    const HEADER_SIZE: usize = 32;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetWindowRgn(hwnd: Handle, region: Handle, redraw: i32) -> i32;
        fn GetWindowRect(hwnd: Handle, rect: *mut Rect) -> i32;
        fn ClientToScreen(hwnd: Handle, point: *mut Point) -> i32;
    }
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> Handle;
        fn ExtCreateRegion(xform: *const c_void, count: u32, data: *const c_void) -> Handle;
        fn DeleteObject(object: Handle) -> i32;
    }
    /// Owned GDI region; deleted on drop unless ownership passed to the OS.
    struct Region(Handle);
    impl Region {
        fn new(left: i32, top: i32, right: i32, bottom: i32) -> Result<Self, String> {
            // SAFETY: plain value arguments; a null result is checked.
            let handle = unsafe { CreateRectRgn(left, top, right, bottom) };
            if handle.is_null() { Err("CreateRectRgn failed".to_owned()) } else { Ok(Self(handle)) }
        }
        /// One `ExtCreateRegion` call over `RGNDATAHEADER` + `RECT[]`; no rectangles gives an empty region.
        fn from_rects(rects: &[Rect]) -> Result<Self, String> {
            let Some(first) = rects.first() else { return Self::new(0, 0, 0, 0) };
            let bound = rects.iter().fold(*first, |b, r| Rect {
                left: b.left.min(r.left),
                top: b.top.min(r.top),
                right: b.right.max(r.right),
                bottom: b.bottom.max(r.bottom),
            });
            let rects_bytes = std::mem::size_of_val(rects);
            let total = HEADER_SIZE + rects_bytes;
            // i32 words keep the 4-byte alignment RGNDATA needs; header is 8 words, then 4 per rectangle.
            let mut data: Vec<i32> = Vec::with_capacity(total / 4);
            let to_i32 = |value: usize| i32::try_from(value).map_err(|_| "clip rectangle out of range".to_owned());
            data.extend([HEADER_SIZE as i32, RDH_RECTANGLES, to_i32(rects.len())?, to_i32(rects_bytes)?]);
            data.extend([bound.left, bound.top, bound.right, bound.bottom]);
            for r in rects {
                data.extend([r.left, r.top, r.right, r.bottom]);
            }
            // SAFETY: `data` is a live RGNDATA-layout buffer of exactly `total` bytes; a null result is checked.
            let handle = unsafe { ExtCreateRegion(std::ptr::null(), to_i32(total)? as u32, data.as_ptr().cast()) };
            if handle.is_null() { Err("ExtCreateRegion failed".to_owned()) } else { Ok(Self(handle)) }
        }
        fn into_raw(self) -> Handle {
            let handle = self.0;
            std::mem::forget(self);
            handle
        }
    }
    impl Drop for Region {
        fn drop(&mut self) {
            // SAFETY: the handle is a live region we own. Drop cannot report a failed deletion.
            let _ = unsafe { DeleteObject(self.0) };
        }
    }

    fn hwnd(window: &Window) -> Result<Handle, String> {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let handle = window.window_handle().map_err(|error| format!("window handle: {error}"))?;
        match handle.as_raw() {
            RawWindowHandle::Win32(handle) => Ok(handle.hwnd.get() as Handle),
            _ => Err("Window&Clip needs a Win32 window".to_owned()),
        }
    }

    pub(super) fn shaping(window: &Window) -> Option<Shaping> {
        hwnd(window).is_ok().then_some(Shaping::Native)
    }

    /// Offset of the client origin inside the window rectangle: `SetWindowRgn` coordinates are window-relative.
    fn client_offset(hwnd: Handle) -> Result<(i32, i32), String> {
        let (mut rect, mut origin) = (Rect::default(), Point::default());
        // SAFETY: valid out pointers to repr(C) structs.
        unsafe {
            if GetWindowRect(hwnd, &mut rect) == 0 {
                return Err("GetWindowRect failed".to_owned());
            }
            if ClientToScreen(hwnd, &mut origin) == 0 {
                return Err("ClientToScreen failed".to_owned());
            }
        }
        Ok((origin.x - rect.left, origin.y - rect.top))
    }

    pub(super) fn set(window: &Window, rectangles: Option<&[(u32, u32, u32, u32)]>) -> Result<(), String> {
        let hwnd = hwnd(window)?;
        let region = match rectangles {
            None => std::ptr::null_mut(),
            Some(rectangles) => {
                let (dx, dy) = client_offset(hwnd)?;
                let out_of_range = || "clip rectangle out of range".to_owned();
                let add = |base: u32, offset: i32, extra: u32| -> Result<i32, String> {
                    let value = i64::from(base) + i64::from(offset) + i64::from(extra);
                    i32::try_from(value).map_err(|_| out_of_range())
                };
                let mut rects = Vec::with_capacity(rectangles.len());
                for &(x, y, w, h) in rectangles {
                    // Empty rectangles contributed nothing to the former union.
                    if w != 0 && h != 0 {
                        rects.push(Rect {
                            left: add(x, dx, 0)?,
                            top: add(y, dy, 0)?,
                            right: add(x, dx, w)?,
                            bottom: add(y, dy, h)?,
                        });
                    }
                }
                Region::from_rects(&rects)?.into_raw()
            }
        };
        // SAFETY: on success the OS owns `region`; on failure it does not and we release it.
        if unsafe { SetWindowRgn(hwnd, region, 1) } == 0 {
            if !region.is_null() {
                drop(Region(region));
            }
            return Err("SetWindowRgn failed".to_owned());
        }
        Ok(())
    }
}

#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
mod imp {
    use super::Shaping;
    use winit::window::Window;

    pub(super) fn shaping(_: &Window) -> Option<Shaping> {
        None
    }

    pub(super) fn set(_: &Window, _: Option<&[(u32, u32, u32, u32)]>) -> Result<(), String> {
        Err("Window&Clip is unsupported on this platform (needs X11 or Win32)".to_owned())
    }
}

#[cfg(test)]
#[cfg(all(unix, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn x11_clip_rectangles_use_signed_positions_and_unsigned_sizes() {
        for size in [0, 32_767, 32_768, 65_535] {
            let rectangle = imp::rectangle((32_767, 32_767, size, size)).unwrap();
            assert_eq!((rectangle.x, rectangle.y), (32_767, 32_767));
            assert_eq!((u32::from(rectangle.width), u32::from(rectangle.height)), (size, size));
        }
        for input in [(32_768, 0, 1, 1), (0, 32_768, 1, 1), (0, 0, 65_536, 1), (0, 0, 1, 65_536)] {
            assert!(imp::rectangle(input).is_err(), "{input:?}");
        }
    }
}
