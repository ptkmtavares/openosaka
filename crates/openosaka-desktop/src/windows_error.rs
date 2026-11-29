//! Fatal errors for Windows processes started without a standard error handle.

use std::ffi::c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> *mut c_void;
    fn GetHandleInformation(handle: *mut c_void, flags: *mut u32) -> i32;
    fn GetLastError() -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(window: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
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

/// Shows a fatal error only when standard error is missing or invalid, not when it is redirected.
pub fn show_if_unavailable(message: &str) {
    if stderr_unavailable() {
        let text: Vec<u16> = message.replace('\0', "�").encode_utf16().chain(Some(0)).collect();
        let title: Vec<u16> = "OpenOsaka\0".encode_utf16().collect();
        // SAFETY: both pointers refer to NUL-terminated buffers alive until MessageBoxW returns; no owner window is used.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x10) };
    }
}
