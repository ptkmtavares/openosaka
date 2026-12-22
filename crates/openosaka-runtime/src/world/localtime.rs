//! The local date and time of day. Where the platform has no local clock to ask, they are UTC.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use openosaka_sim::{Date, original::DAY_SECONDS};

/// How often a running world asks for the date: a new day is seen within a second.
const CHECK_EVERY: Duration = Duration::from_secs(1);

/// The date and the time of day in seconds of a moment.
#[derive(Clone, Copy)]
pub(super) struct LocalTime {
    pub(super) date: Date,
    pub(super) seconds: f32,
}

/// The local date and time now.
pub(super) fn now() -> LocalTime {
    at(now_ms())
}

/// The local date and time at `now_ms`, in milliseconds since the Unix epoch.
pub(super) fn at(now_ms: u64) -> LocalTime {
    let epoch = now_ms / 1000;
    system(epoch).unwrap_or_else(|| {
        let day = DAY_SECONDS as u64;
        LocalTime { date: Date::from_unix_days(epoch / day).unwrap_or(Date::FIXED), seconds: (epoch % day) as f32 }
    })
}

/// Wall-clock milliseconds since the Unix epoch (`0` before it).
pub(super) fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).ok().and_then(|d| u64::try_from(d.as_millis()).ok()).unwrap_or(0)
}

/// Watches the local date for a world that follows it.
#[derive(Default)]
pub(super) struct Calendar {
    checked: Option<Instant>,
}

impl Calendar {
    /// The local date, at most once every [`CHECK_EVERY`]; `None` in between.
    pub(super) fn date(&mut self) -> Option<Date> {
        let now_instant = Instant::now();
        if self.checked.is_some_and(|checked| now_instant.duration_since(checked) < CHECK_EVERY) {
            return None;
        }
        self.checked = Some(now_instant);
        Some(now().date)
    }
}

/// The local date and time for the Unix time `epoch`, from the C library's `localtime_r`.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn system(epoch: u64) -> Option<LocalTime> {
    use std::ffi::{c_char, c_int, c_long};
    /// The year `tm_year` counts from.
    const TM_YEAR_BASE: c_int = 1900;
    #[repr(C)]
    struct Tm {
        seconds: c_int,
        minute: c_int,
        hour: c_int,
        day: c_int,
        month: c_int,
        year: c_int,
        weekday: c_int,
        yearday: c_int,
        dst: c_int,
        offset: c_long,
        zone: *const c_char,
    }
    unsafe extern "C" {
        fn localtime_r(seconds: *const i64, output: *mut Tm) -> *mut Tm;
    }
    let seconds = i64::try_from(epoch).ok()?;
    let mut output = std::mem::MaybeUninit::uninit();
    // SAFETY: 64-bit Linux time_t and struct tm match these C layouts. `output` is writable; a non-null result
    // guarantees it was initialized, and the zone pointer is never dereferenced.
    let output = unsafe {
        if localtime_r(&seconds, output.as_mut_ptr()).is_null() {
            return None;
        }
        output.assume_init()
    };
    let date = Date::new(
        u16::try_from(output.year.checked_add(TM_YEAR_BASE)?).ok()?,
        u8::try_from(output.month.checked_add(1)?).ok()?,
        u8::try_from(output.day).ok()?,
    )?;
    Some(LocalTime { date, seconds: (output.hour * 3600 + output.minute * 60 + output.seconds) as f32 })
}

/// The local date and time. Windows reads them from the system, so the epoch time is not needed.
#[cfg(windows)]
fn system(_: u64) -> Option<LocalTime> {
    #[repr(C)]
    struct Win32SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(output: *mut Win32SystemTime);
    }
    let mut output = std::mem::MaybeUninit::uninit();
    // SAFETY: GetLocalTime initializes a writable SYSTEMTIME, laid out as eight consecutive WORDs.
    let output = unsafe {
        GetLocalTime(output.as_mut_ptr());
        output.assume_init()
    };
    let date = Date::new(output.year, u8::try_from(output.month).ok()?, u8::try_from(output.day).ok()?)?;
    let seconds = f32::from(output.hour) * 3600.0 + f32::from(output.minute) * 60.0 + f32::from(output.second);
    Some(LocalTime { date, seconds })
}

/// No local clock to ask on this platform: the caller takes UTC.
#[cfg(not(any(windows, all(target_os = "linux", target_pointer_width = "64"))))]
fn system(_: u64) -> Option<LocalTime> {
    None
}
