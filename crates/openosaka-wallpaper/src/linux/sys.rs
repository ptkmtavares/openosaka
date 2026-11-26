//! The only unsafe libc calls of the Linux frontend (std has no `poll` or signal handlers): wait
//! on the Wayland socket and a wake socket with a timeout, and turn SIGINT/SIGTERM into a flag
//! plus a wake byte. Declared by hand; libc is already linked by std.
use std::{
    ffi::{c_int, c_ulong, c_void},
    io::{Read, Write},
    os::{
        fd::{AsRawFd, RawFd},
        unix::net::UnixStream,
    },
    sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, Ordering},
    time::Duration,
};

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

const POLLIN: i16 = 1;
const SIGINT: c_int = 2;
const SIGTERM: c_int = 15;

unsafe extern "C" {
    fn poll(fds: *mut PollFd, nfds: c_ulong, timeout: c_int) -> c_int;
    fn signal(signum: c_int, handler: extern "C" fn(c_int)) -> usize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
}

/// Blocks until `fds[i]` is readable (`true` at `i`), the timeout elapses, or a signal arrives
/// (all `false`). `None` waits indefinitely.
pub(super) fn wait(fds: [RawFd; 2], timeout: Option<Duration>) -> [bool; 2] {
    let mut set = fds.map(|fd| PollFd { fd, events: POLLIN, revents: 0 });
    // Round up so a sub-millisecond deadline does not turn into a spin of zero-timeout polls.
    let ms = timeout.map_or(-1, |t| t.as_micros().div_ceil(1000).min(i32::MAX as u128) as c_int);
    // SAFETY: `set` is a live array of two `pollfd`s for the duration of the call.
    let n = unsafe { poll(set.as_mut_ptr(), 2, ms) };
    if n <= 0 {
        return [false; 2];
    }
    // POLLHUP/POLLERR also mean "go read and see".
    [set[0].revents != 0, set[1].revents != 0]
}

#[repr(u8)]
#[derive(Clone, Copy)]
pub(super) enum Exit {
    Running,
    Quit,
    Switch,
}

/// A nonblocking self-pipe that lets other threads and signal handlers interrupt [`wait`].
pub(super) struct Wake {
    tx: UnixStream,
    rx: UnixStream,
    exit: AtomicU8,
    /// The speed the tray asked for, in thousandths of the original's; `0` when none is waiting.
    speed: AtomicU32,
}

impl Wake {
    pub(super) fn new() -> std::io::Result<Self> {
        let (tx, rx) = UnixStream::pair()?;
        tx.set_nonblocking(true)?;
        rx.set_nonblocking(true)?;
        Ok(Self { tx, rx, exit: AtomicU8::new(Exit::Running as u8), speed: AtomicU32::new(0) })
    }

    pub(super) fn notify(&self) {
        // A full socket means a wake is already pending.
        let _ = (&self.tx).write(&[1]);
    }

    /// Requests the wallpaper's normal shutdown, even if it is waiting with no visible outputs.
    pub(super) fn request_stop(&self, exit: Exit) {
        let _ = self.exit.compare_exchange(Exit::Running as u8, exit as u8, Ordering::Release, Ordering::Relaxed);
        self.notify();
    }

    /// Asks the loop to run the game at `milli` (not `0`), even if it is waiting with no visible outputs.
    pub(super) fn request_speed(&self, milli: u32) {
        self.speed.store(milli, Ordering::Release);
        self.notify();
    }

    /// The speed the tray asked for since the last call.
    pub(super) fn take_speed(&self) -> Option<u32> {
        Some(self.speed.swap(0, Ordering::Acquire)).filter(|&milli| milli != 0)
    }

    pub(super) fn requested_exit(&self) -> Exit {
        match self.exit.load(Ordering::Acquire) {
            exit if exit == Exit::Quit as u8 => Exit::Quit,
            exit if exit == Exit::Switch as u8 => Exit::Switch,
            _ => Exit::Running,
        }
    }

    pub(super) fn fd(&self) -> RawFd {
        self.rx.as_raw_fd()
    }

    pub(super) fn drain(&self) {
        let mut buf = [0u8; 64];
        while matches!((&self.rx).read(&mut buf), Ok(n) if n > 0) {}
    }

    /// Makes SIGINT and SIGTERM set [`stopped`] and wake this pipe. One per process.
    pub(super) fn stop_on_signals(&self) {
        WAKE_FD.store(self.tx.as_raw_fd(), Ordering::Relaxed);
        for sig in [SIGINT, SIGTERM] {
            // SAFETY: `on_signal` is async-signal-safe: an atomic store and `write(2)`.
            unsafe { signal(sig, on_signal) };
        }
    }
}

static STOP: AtomicBool = AtomicBool::new(false);
static WAKE_FD: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_signal(_: c_int) {
    STOP.store(true, Ordering::Relaxed);
    let fd = WAKE_FD.load(Ordering::Relaxed);
    // SAFETY: `fd` is the wake socket, owned by the `Wake` that outlives the handlers' use.
    unsafe { write(fd, [1u8].as_ptr().cast(), 1) };
}

pub(super) fn stopped() -> bool {
    STOP.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_times_out_then_wakes() {
        let wake = Wake::new().unwrap();
        let other = Wake::new().unwrap();
        let start = std::time::Instant::now();
        assert_eq!(wait([other.fd(), wake.fd()], Some(Duration::from_millis(20))), [false, false]);
        assert!(start.elapsed() >= Duration::from_millis(19));
        wake.notify();
        assert_eq!(wait([other.fd(), wake.fd()], None), [false, true]);
        wake.drain();
        assert_eq!(wait([other.fd(), wake.fd()], Some(Duration::ZERO)), [false, false]);
    }

    #[test]
    fn a_requested_speed_wakes_the_loop_and_the_last_request_wins() {
        let wake = Wake::new().unwrap();
        let other = Wake::new().unwrap();
        assert_eq!(wake.take_speed(), None);
        wake.request_speed(2000);
        wake.request_speed(500);
        assert_eq!(wait([other.fd(), wake.fd()], Some(Duration::ZERO)), [false, true], "the request woke the loop");
        wake.drain();
        assert_eq!(wake.take_speed(), Some(500));
        assert_eq!(wake.take_speed(), None, "taken once");
    }
}
