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
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, Ordering},
    },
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
    fn __errno_location() -> *mut c_int;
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
    pub(super) fn stop_on_signals(&self) -> std::io::Result<()> {
        // Both ends must outlive any handler that has already loaded the descriptor.
        let sockets = (self.tx.try_clone()?, self.rx.try_clone()?);
        SIGNAL_SOCKETS.set(sockets).map_err(|_| std::io::Error::other("signal wake is already installed"))?;
        if let Some((tx, _)) = SIGNAL_SOCKETS.get() {
            WAKE_FD.store(tx.as_raw_fd(), Ordering::Relaxed);
        }
        for sig in [SIGINT, SIGTERM] {
            // SAFETY: `on_signal` preserves errno and uses only atomics and async-signal-safe calls.
            if unsafe { signal(sig, on_signal) } == usize::MAX {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(())
    }
}

static STOP: AtomicBool = AtomicBool::new(false);
static WAKE_FD: AtomicI32 = AtomicI32::new(-1);
static SIGNAL_SOCKETS: OnceLock<(UnixStream, UnixStream)> = OnceLock::new();

extern "C" fn on_signal(_: c_int) {
    // SAFETY: errno is thread-local and remains valid throughout this signal handler.
    unsafe {
        let errno = __errno_location();
        let saved = *errno;
        STOP.store(true, Ordering::Relaxed);
        let fd = WAKE_FD.load(Ordering::Relaxed);
        if fd >= 0 {
            // Both ends remain open for the process lifetime, including during shutdown.
            write(fd, [1u8].as_ptr().cast(), 1);
        }
        *errno = saved;
    }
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
        assert_eq!(wait([other.fd(), wake.fd()], Some(Duration::from_millis(20))), [false, false]);
        wake.notify();
        assert_eq!(wait([other.fd(), wake.fd()], Some(Duration::from_secs(1))), [false, true]);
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

    #[test]
    fn termination_signal_wakes_and_preserves_errno_after_shutdown() {
        const CHILD: &str = "OPENOSAKA_SIGNAL_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let _scratch = openosaka_testkit::Scratch::exclusive("wallpaper-signal-child");
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "linux::sys::tests::termination_signal_wakes_and_preserves_errno_after_shutdown"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"), "child did not run the test");
            return;
        }

        use std::os::fd::{FromRawFd, OwnedFd};

        unsafe extern "C" {
            #[expect(clashing_extern_declarations, reason = "SIG_DFL is the null handler on Linux")]
            #[link_name = "signal"]
            fn reset_signal(signal: c_int, handler: usize) -> usize;
            fn dup2(old: c_int, new: c_int) -> c_int;
            fn raise(signal: c_int) -> c_int;
        }
        let wake = Wake::new().unwrap();
        wake.stop_on_signals().unwrap();
        // SAFETY: SIGTERM has been installed above and raise targets this thread.
        assert_eq!(unsafe { raise(SIGTERM) }, 0);
        assert!(stopped());
        assert_eq!(wait([wake.fd(), wake.fd()], Some(Duration::from_secs(1))), [true, true]);
        wake.drain();
        let mut writer = &wake.tx;
        let error = loop {
            if let Err(error) = writer.write(&[0; 4096]) {
                break error;
            }
        };
        assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
        let old_fd = wake.tx.as_raw_fd();
        let (replacement, mut observer) = UnixStream::pair().unwrap();
        observer.set_nonblocking(true).unwrap();
        // SAFETY: signals run in this isolated child; errno is thread-local, and old_fd is closed before dup2 and owned once.
        unsafe {
            let errno = __errno_location();
            *errno = 33;
            assert_eq!(raise(SIGTERM), 0);
            assert_eq!(*errno, 33);
            assert_ne!(reset_signal(13, 0), usize::MAX);
            drop(wake);
            *errno = 33;
            assert_eq!(raise(SIGTERM), 0);
            assert_eq!(*errno, 33);
            // Reuse the original descriptor for an unrelated socket. The handler must not write into it.
            assert_eq!(dup2(replacement.as_raw_fd(), old_fd), old_fd);
            let reused = OwnedFd::from_raw_fd(old_fd);
            assert_eq!(raise(SIGTERM), 0);
            let mut byte = [0];
            assert_eq!(observer.read(&mut byte).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
            drop(reused);
        }
    }
}
