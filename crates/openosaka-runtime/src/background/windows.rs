//! Windows: EcoQoS, the process power-throttling state (`SetProcessInformation(ProcessPowerThrottling)`), declared by
//! hand like the wallpaper's Win32 FFI (no `windows-sys`). Written from the documentation, NOT native-verified.
//!
//! The state is per process: whichever thread calls it, every thread of the process follows, the GPU driver's
//! included. A frontend that is always background (the wallpaper) and one that is background while hidden (the window)
//! both ask through the pass thread.
use std::{ffi::c_void, io, mem::size_of};

use super::{Hook, Level};

/// `PROCESS_INFORMATION_CLASS::ProcessPowerThrottling` (`processthreadsapi.h`).
const PROCESS_POWER_THROTTLING: i32 = 4;
/// `PROCESS_POWER_THROTTLING_CURRENT_VERSION`.
const CURRENT_VERSION: u32 = 1;
/// `PROCESS_POWER_THROTTLING_EXECUTION_SPEED`: run at an efficient, lower frequency (on hybrid CPUs, on the efficiency
/// cores): EcoQoS.
const EXECUTION_SPEED: u32 = 0x1;
/// `PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION` (Windows 11): the process's timers are no longer held at a finer
/// resolution than the system's, so they coalesce. Only while nothing is shown: a shown game paces 16.7 ms updates
/// and its sleeps must not round up to the system's 15.6 ms tick.
const IGNORE_TIMER_RESOLUTION: u32 = 0x4;

/// `PROCESS_POWER_THROTTLING_STATE`: `control_mask` names the bits the process controls, `state_mask` their values.
/// Both `0` returns the process to the system's own policy.
#[repr(C)]
struct PowerThrottlingState {
    version: u32,
    control_mask: u32,
    state_mask: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    /// A pseudo handle (`-1`) for the calling process: it needs no closing.
    fn GetCurrentProcess() -> isize;
    fn SetProcessInformation(process: isize, class: i32, information: *const c_void, size: u32) -> i32;
}

/// What this platform does for a [`Level`].
pub(super) struct Os;

impl Hook for Os {
    /// The whole process. [`Level::Hidden`] adds [`IGNORE_TIMER_RESOLUTION`], which a Windows older than 11 refuses:
    /// the call then runs again with [`EXECUTION_SPEED`] alone, so only a refusal of that is an error.
    fn set(&self, level: Level) -> io::Result<()> {
        match level {
            Level::Foreground => throttling(0, 0),
            Level::Background => throttling(EXECUTION_SPEED, EXECUTION_SPEED),
            Level::Hidden => {
                let both = EXECUTION_SPEED | IGNORE_TIMER_RESOLUTION;
                throttling(both, both).or_else(|_| throttling(EXECUTION_SPEED, EXECUTION_SPEED))
            }
        }
    }
}

/// Sets the process's power-throttling bits: `control` are the ones this process decides, `state` their values.
fn throttling(control: u32, state: u32) -> io::Result<()> {
    let info = PowerThrottlingState { version: CURRENT_VERSION, control_mask: control, state_mask: state };
    // SAFETY: `GetCurrentProcess` takes nothing and returns the process pseudo handle. `SetProcessInformation` reads
    // `size_of::<PowerThrottlingState>()` bytes from `info`, a live `repr(C)` value of exactly that layout, and
    // keeps no pointer to it past the call.
    let ok = unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            PROCESS_POWER_THROTTLING,
            (&raw const info).cast(),
            size_of::<PowerThrottlingState>() as u32,
        )
    };
    if ok != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// The event-loop thread of a frontend that is always background work: nothing of its own on Windows, the process-wide
/// state the pass thread sets covers it.
pub(super) fn relax_event_loop() -> io::Result<()> {
    Ok(())
}
