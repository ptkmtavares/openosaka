//! Fatal errors for Windows processes started without a standard error handle.

#[path = "message_box.rs"]
mod message_box;

use std::ffi::c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> *mut c_void;
    fn GetHandleInformation(handle: *mut c_void, flags: *mut u32) -> i32;
    fn GetLastError() -> u32;
}

/// Whether standard error is missing or invalid rather than a console, pipe or file.
pub fn stderr_unavailable() -> bool {
    const STD_ERROR_HANDLE: u32 = (-12_i32) as u32;
    const ERROR_INVALID_HANDLE: u32 = 6;
    // SAFETY: GetStdHandle returns a process-owned handle; flags points to writable storage. Neither call takes ownership.
    unsafe {
        let handle = GetStdHandle(STD_ERROR_HANDLE);
        if handle.is_null() || handle == (-1_isize) as *mut c_void {
            true
        } else {
            let mut flags = 0;
            GetHandleInformation(handle, &raw mut flags) == 0 && GetLastError() == ERROR_INVALID_HANDLE
        }
    }
}

/// Shows a fatal error when standard error is unavailable or the handoff has no diagnostic reader.
pub fn show_if_unavailable(message: &str) {
    if std::env::var_os("OPENOSAKA_DETACHED_HANDOFF").is_some() || stderr_unavailable() {
        message_box::show(message);
    }
}
