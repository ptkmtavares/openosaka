//! Windows: the two programs are GUI executables, so a double click opens no console window. Started from a terminal
//! they still print there, as console programs do: [`attach_parent_console`] connects the standard streams that the
//! start left unset to the terminal's console. A terminal does not wait for a GUI program, so the prompt comes back at
//! once and the exit status is not in `%ERRORLEVEL%`; `start /wait` waits.

use std::ffi::c_void;
use std::fs::OpenOptions;
use std::os::windows::io::IntoRawHandle;

/// `ATTACH_PARENT_PROCESS`, `(DWORD)-1`: the console of the parent process. Source: `AttachConsole` in the Windows API.
const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
/// `STD_INPUT_HANDLE`, `(DWORD)-10`. Source: `GetStdHandle` in the Windows API.
const STD_INPUT_HANDLE: u32 = 0xFFFF_FFF6;
/// `STD_OUTPUT_HANDLE`, `(DWORD)-11`. Source: `GetStdHandle` in the Windows API.
const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5;
/// `STD_ERROR_HANDLE`, `(DWORD)-12`. Source: `GetStdHandle` in the Windows API.
const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn AttachConsole(process_id: u32) -> i32;
    fn GetStdHandle(std_handle: u32) -> *mut c_void;
    fn SetStdHandle(std_handle: u32, handle: *mut c_void) -> i32;
}

/// Whether a standard handle leads anywhere: a GUI program started by a double click has none (null), and
/// `INVALID_HANDLE_VALUE` is all ones.
fn is_set(handle: *mut c_void) -> bool {
    !handle.is_null() && handle as usize != usize::MAX
}

/// The standard handle `id`, if the start gave the program one.
fn standard(id: u32) -> Option<*mut c_void> {
    // SAFETY: `GetStdHandle` takes a constant selector and reads no memory of ours.
    let handle = unsafe { GetStdHandle(id) };
    is_set(handle).then_some(handle)
}

/// Connects the standard streams that the start left unset to the console of the terminal that started the program, if
/// there is one. Streams that were redirected (a pipe, a file) are left as they are. Returns whether standard error
/// reaches somewhere afterwards.
pub fn attach_parent_console() -> bool {
    let streams = [
        (STD_INPUT_HANDLE, "CONIN$", true),
        (STD_OUTPUT_HANDLE, "CONOUT$", false),
        (STD_ERROR_HANDLE, "CONOUT$", false),
    ];
    if streams.iter().all(|(id, ..)| standard(*id).is_some()) {
        return true;
    }
    // SAFETY: `AttachConsole` takes a process selector and no pointers; it fails when the parent has no console.
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
        return standard(STD_ERROR_HANDLE).is_some();
    }
    for (id, device, input) in streams {
        if standard(id).is_some() {
            continue;
        }
        let Ok(file) = OpenOptions::new().read(input).write(!input).open(device) else { continue };
        // The handle stays open for the life of the process: the standard stream is its owner from here on.
        let handle = file.into_raw_handle();
        // SAFETY: `handle` is a console handle just opened and now owned by nobody else; `SetStdHandle` stores it.
        unsafe { SetStdHandle(id, handle) };
    }
    standard(STD_ERROR_HANDLE).is_some()
}
