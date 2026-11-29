//! Native fatal error dialog shared with the Windows desktop launchers.

use std::ffi::c_void;

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(window: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
}

/// Displays an ownerless error using Win32 `MB_ICONERROR`.
pub(crate) fn show(message: &str) {
    /// Error icon flag. Source: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-messageboxw
    const MB_ICONERROR: u32 = 0x10;

    let text: Vec<u16> = message.replace('\0', "�").encode_utf16().chain(Some(0)).collect();
    let title: Vec<u16> = "OpenOsaka\0".encode_utf16().collect();
    // SAFETY: both pointers refer to NUL-terminated buffers alive until MessageBoxW returns; no owner window is used.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR) };
}
