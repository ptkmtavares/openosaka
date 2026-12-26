//! Ctrl+C for the commands that leave something half made, `mod dev` and `debug record`: it only raises a flag, so that
//! the command removes what it made. The processes it started are kept out of the signal's reach, to be closed in order.
use std::{
    io,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};

static REQUESTED: AtomicBool = AtomicBool::new(false);

/// Whether the command was asked to end.
pub(crate) fn requested() -> bool {
    REQUESTED.load(Ordering::Relaxed)
}

/// Turns SIGINT, SIGTERM and SIGHUP into [`requested`].
#[cfg(unix)]
pub(crate) fn install() -> io::Result<()> {
    use std::ffi::c_int;

    const SIGHUP: c_int = 1;
    const SIGINT: c_int = 2;
    const SIGTERM: c_int = 15;
    const SIG_ERR: usize = usize::MAX;

    unsafe extern "C" {
        fn signal(signum: c_int, handler: extern "C" fn(c_int)) -> usize;
    }
    extern "C" fn on_signal(_: c_int) {
        REQUESTED.store(true, Ordering::Relaxed);
    }
    for signum in [SIGHUP, SIGINT, SIGTERM] {
        // SAFETY: the handler only stores an atomic, which a signal handler may do, and it lives as long as the program.
        if unsafe { signal(signum, on_signal) } == SIG_ERR {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Turns Ctrl+C and Ctrl+Break into [`requested`].
#[cfg(windows)]
pub(crate) fn install() -> io::Result<()> {
    const CTRL_C_EVENT: u32 = 0;
    const CTRL_BREAK_EVENT: u32 = 1;

    unsafe extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }
    unsafe extern "system" fn on_control(event: u32) -> i32 {
        // Zero leaves the event, a closed console above all, to the system: the window then sees its pipe end.
        let handled = matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT);
        if handled {
            REQUESTED.store(true, Ordering::Relaxed);
        }
        i32::from(handled)
    }
    // SAFETY: the handler only reads its argument and stores an atomic, and it lives as long as the program.
    if unsafe { SetConsoleCtrlHandler(Some(on_control), 1) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn install() -> io::Result<()> {
    Ok(())
}

/// Starts `command` in a process group of its own, which Ctrl+C in a terminal does not signal.
pub(crate) fn shield(command: &mut Command) {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    #[cfg(windows)]
    {
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        std::os::windows::process::CommandExt::creation_flags(command, CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(not(any(unix, windows)))]
    let _ = command;
}
