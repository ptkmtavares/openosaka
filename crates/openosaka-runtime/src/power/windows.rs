//! Windows: `GetSystemPowerStatus`, declared by hand like the wallpaper's Win32 FFI (no `windows-sys`). Written from the
//! documentation, NOT native-verified. What the fields mean is plain arithmetic (`classify`), so its tests run
//! everywhere.
#![cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "the call is compiled out off Windows, so only the tested `classify` uses the rest")
)]

/// `SYSTEM_POWER_STATUS` (`winbase.h`); the fields this does not read keep the layout.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct SystemPowerStatus {
    ac_line_status: u8,
    battery_flag: u8,
    _battery_life_percent: u8,
    system_status_flag: u8,
    _battery_life_time: u32,
    _battery_full_life_time: u32,
}

/// `ACLineStatus` 0: the computer runs without the mains (1 is online, 255 unknown).
const AC_OFFLINE: u8 = 0;
/// `BatteryFlag` 128: the computer has no system battery; 255: unknown.
const NO_SYSTEM_BATTERY: u8 = 128;
const BATTERY_UNKNOWN: u8 = 255;
/// `SystemStatusFlag` 1: battery saver is on (the energy saver of Windows 11 sets it too).
const BATTERY_SAVER_ON: u8 = 1;

/// What the status means for a frontend that spends less on battery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Status {
    pub(super) on_battery: bool,
    pub(super) power_saver: bool,
}

/// A desktop (no system battery) is never on battery; an unknown line status is not "on battery" either: a wrong guess
/// would cap a plugged-in computer.
fn classify(status: &SystemPowerStatus) -> Status {
    let has_battery = !matches!(status.battery_flag, NO_SYSTEM_BATTERY | BATTERY_UNKNOWN);
    Status {
        on_battery: has_battery && status.ac_line_status == AC_OFFLINE,
        power_saver: status.system_status_flag & BATTERY_SAVER_ON != 0,
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemPowerStatus(status: *mut SystemPowerStatus) -> i32;
}

/// The system's power status; `None` when the call fails.
#[cfg(windows)]
pub(super) fn status() -> Option<Status> {
    let mut raw = SystemPowerStatus::default();
    // SAFETY: `GetSystemPowerStatus` writes one `SYSTEM_POWER_STATUS` through the pointer, a live `repr(C)` value of
    // exactly that layout, and keeps no pointer to it past the call.
    let ok = unsafe { GetSystemPowerStatus(&raw mut raw) };
    (ok != 0).then(|| classify(&raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(ac_line_status: u8, battery_flag: u8, system_status_flag: u8) -> Status {
        classify(&SystemPowerStatus { ac_line_status, battery_flag, system_status_flag, ..Default::default() })
    }

    #[test]
    fn a_laptop_is_on_battery_when_the_mains_are_offline() {
        assert_eq!(status(0, 1, 0), Status { on_battery: true, power_saver: false });
        assert_eq!(status(1, 8, 0), Status { on_battery: false, power_saver: false }, "charging on the mains");
        assert_eq!(status(0, 1, 1), Status { on_battery: true, power_saver: true }, "battery saver on");
    }

    #[test]
    fn a_desktop_or_an_unknown_status_is_never_on_battery() {
        assert!(!status(0, 128, 0).on_battery, "no system battery");
        assert!(!status(255, 1, 0).on_battery, "unknown line status");
        assert!(!status(0, 255, 0).on_battery, "unknown battery");
    }

    #[test]
    fn battery_saver_is_power_saver_on_the_mains_too() {
        assert!(status(1, 8, 1).power_saver);
        assert!(!status(1, 8, 0).power_saver);
    }
}
