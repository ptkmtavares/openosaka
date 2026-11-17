//! What the system says about power, for the frontends that spend less on battery: the wallpaper's pause policy and the
//! frame cap of the window and the wallpaper ([`frame_cap`]).
//!
//! - **Linux** reads sysfs (`sysfs`: the power supplies and the ACPI platform profile; no daemon, no D-Bus).
//! - **Windows** asks `GetSystemPowerStatus` (`windows`): the line status and battery saver (energy saver is the same
//!   flag). The wallpaper's Windows frontend takes the same facts from the power notices instead and does not read.
//! - Other systems report nothing: never on battery, never saving.
//!
//! A [`Power`] reads on demand and keeps nothing; the caller decides how often ([`POLL`]).
use std::{path::PathBuf, time::Duration};

mod sysfs;
mod windows;

use sysfs::Sysfs;

/// How often a frontend that polls the power state reads it: a change of the power source takes effect within this
/// long. A read is a handful of small files, so this costs nothing, and a longer period would leave a laptop that was
/// just unplugged drawing at full rate for no one's benefit.
pub const POLL: Duration = Duration::from_secs(10);

/// Where the power state comes from.
#[derive(Clone, Debug)]
enum Source {
    Sysfs(Sysfs),
    #[cfg(windows)]
    System,
}

/// The power state of this computer: the system's own, or a fixture directory tree for tests and measurements.
#[derive(Clone, Debug)]
pub struct Power {
    source: Source,
}

impl Power {
    /// The system's own power state.
    #[cfg(not(windows))]
    pub fn system() -> Self {
        Self::at("/")
    }

    /// The system's own power state.
    #[cfg(windows)]
    pub fn system() -> Self {
        Self { source: Source::System }
    }

    /// A sysfs tree rooted at `root` (a fixture directory holding `sys/class/power_supply` and
    /// `sys/firmware/acpi`), on any operating system.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { source: Source::Sysfs(Sysfs::at(root)) }
    }

    /// Whether the computer runs on battery. A desktop is never on battery.
    pub fn on_battery(&self) -> bool {
        match &self.source {
            Source::Sysfs(sysfs) => sysfs.on_battery(),
            #[cfg(windows)]
            Source::System => windows::status().is_some_and(|status| status.on_battery),
        }
    }

    /// Whether the system's power-saving mode is on (Linux: the platform profile `low-power`; Windows: battery or
    /// energy saver).
    pub fn power_saver(&self) -> bool {
        match &self.source {
            Source::Sysfs(sysfs) => sysfs.power_saver(),
            #[cfg(windows)]
            Source::System => windows::status().is_some_and(|status| status.power_saver),
        }
    }

    /// Whether power is being saved: on battery or in the power-saving mode.
    pub fn saving(&self) -> bool {
        self.on_battery() || self.power_saver()
    }
}

/// The frame cap in force, in frames per second (`None` = none): the user's own cap (`None` = none), lowered to
/// `battery_fps` while power is being saved. `battery_fps` 0 leaves the user's cap alone, and a user's cap below
/// `battery_fps` stays: a setting only ever lowers the rate.
pub fn frame_cap(user: Option<u32>, battery_fps: u32, saving: bool) -> Option<u32> {
    if !saving || battery_fps == 0 {
        return user;
    }
    Some(user.map_or(battery_fps, |user| user.min(battery_fps)))
}

#[cfg(test)]
mod tests {
    use openosaka_testkit::Scratch;

    use super::*;

    #[test]
    fn a_cap_only_ever_lowers_the_rate_and_only_while_power_is_saved() {
        // (user cap, battery_fps, saving) -> cap
        for (user, battery, saving, cap) in [
            (Some(60), 30, true, Some(30)),
            (None, 30, true, Some(30)),
            (Some(24), 30, true, Some(24)),
            (Some(30), 30, true, Some(30)),
            (Some(60), 30, false, Some(60)),
            (None, 30, false, None),
            (Some(60), 0, true, Some(60)),
            (None, 0, true, None),
            (Some(144), 15, true, Some(15)),
        ] {
            assert_eq!(frame_cap(user, battery, saving), cap, "user {user:?}, battery {battery}, saving {saving}");
        }
    }

    /// A tree with the files the kernel would provide, written the way the sysfs tests write them.
    fn tree(scratch: &Scratch, files: &[(&str, &str)]) -> Power {
        for (path, text) in files {
            let path = scratch.join(path);
            std::fs::create_dir_all(path.parent().expect("fixture paths have a parent")).expect("fixture directory");
            std::fs::write(path, text).expect("fixture file");
        }
        Power::at(scratch.to_path_buf())
    }

    #[test]
    fn a_fixture_tree_tells_battery_and_power_saver_apart() {
        let scratch = Scratch::new("power-fixture");
        let power = tree(
            &scratch,
            &[
                ("sys/class/power_supply/BAT0/type", "Battery\n"),
                ("sys/class/power_supply/AC/type", "Mains\n"),
                ("sys/class/power_supply/AC/online", "1\n"),
                ("sys/firmware/acpi/platform_profile", "balanced\n"),
            ],
        );
        assert!(!power.saving(), "mains online, balanced profile");
        tree(&scratch, &[("sys/class/power_supply/AC/online", "0\n")]);
        assert!(power.on_battery() && !power.power_saver() && power.saving(), "unplugged");
        tree(
            &scratch,
            &[("sys/class/power_supply/AC/online", "1\n"), ("sys/firmware/acpi/platform_profile", "low-power\n")],
        );
        assert!(!power.on_battery() && power.power_saver() && power.saving(), "plugged, power saver");
    }
}
