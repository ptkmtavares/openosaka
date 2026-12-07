//! Power state read from sysfs. No daemon and no D-Bus: two directories the kernel fills in. The root is `/` for a real
//! run; the tests and the frontends' test option point it at a fixture directory so the user's `/sys` is never involved.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// The power supplies the kernel registers, below the root.
const POWER_SUPPLY: &str = "sys/class/power_supply";

/// The ACPI platform profile, below the root. Laptops that have one list it among `low-power`, `balanced` and
/// `performance`.
const PLATFORM_PROFILE: &str = "sys/firmware/acpi/platform_profile";

/// The platform profile that means "save power". Other names (`quiet`, `cool`) are about noise and heat, not energy.
const LOW_POWER: &str = "low-power";

/// A sysfs tree: the real one or a fixture.
#[derive(Clone, Debug)]
pub(super) struct Sysfs {
    root: PathBuf,
}

impl Sysfs {
    /// A tree rooted at `root` (a fixture directory holding `sys/class/power_supply` and `sys/firmware/acpi`).
    pub(super) fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Whether the computer runs on battery: a battery of the computer exists and no external supply is online. A
    /// desktop has no battery and is never on battery. Supplies with `scope` `Device` belong to peripherals and do not
    /// count; a battery with `present` 0 does not count either.
    pub(super) fn on_battery(&self) -> bool {
        let Ok(supplies) = fs::read_dir(self.root.join(POWER_SUPPLY)) else { return false };
        let (mut battery, mut external) = (false, false);
        for supply in supplies.flatten() {
            let dir = supply.path();
            let Some(kind) = read(&dir, "type") else { continue };
            if kind == "Battery" {
                battery |=
                    read(&dir, "scope").as_deref() != Some("Device") && read(&dir, "present").as_deref() != Some("0");
            } else if is_external_supply(&kind) {
                external |=
                    read(&dir, "online").as_deref() == Some("1") && read(&dir, "scope").as_deref() != Some("Device");
            }
        }
        battery && !external
    }

    /// Whether the platform profile is `low-power`. A machine without a profile is never in it.
    pub(super) fn power_saver(&self) -> bool {
        fs::read_to_string(self.root.join(PLATFORM_PROFILE)).is_ok_and(|profile| profile.trim() == LOW_POWER)
    }
}

/// A supply type that is power coming into the computer: the kernel's `Mains`, `Wireless` (a Qi pad), `BrickID` (an
/// Apple charger brick) and the `USB` family (`USB`, `USB_C`, `USB_PD`, ...). A `UPS` is not: it reports a battery
/// behind the mains the computer is on. Source: `power_supply_type_text` of the Linux kernel's `power_supply_sysfs.c`.
fn is_external_supply(kind: &str) -> bool {
    matches!(kind, "Mains" | "Wireless" | "BrickID") || kind.starts_with("USB")
}

/// The trimmed text of `dir/name`, `None` when the file is missing or unreadable.
fn read(dir: &Path, name: &str) -> Option<String> {
    fs::read_to_string(dir.join(name)).ok().map(|text| text.trim().to_owned())
}

/// Writes the fixture `files` (path below `root`, text) the way the kernel would provide them.
#[cfg(test)]
pub(super) fn write_tree(root: &Path, files: &[(&str, &str)]) {
    for (relative, text) in files {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().expect("fixture paths have a parent")).expect("fixture directory");
        fs::write(path, text).expect("fixture file");
    }
}

#[cfg(test)]
mod tests {
    use openosaka_testkit::Scratch;

    use super::*;

    /// A fixture tree under a scratch directory, with one function per file the kernel would provide.
    struct Tree<'a>(&'a Scratch);

    impl Tree<'_> {
        fn file(&self, relative: &str, text: &str) {
            write_tree(self.0, &[(relative, text)]);
        }

        fn supply(&self, name: &str, files: &[(&str, &str)]) {
            for (file, text) in files {
                self.file(&format!("{POWER_SUPPLY}/{name}/{file}"), text);
            }
        }

        fn sysfs(&self) -> Sysfs {
            Sysfs::at(self.0.to_path_buf())
        }
    }

    #[test]
    fn a_desktop_without_a_battery_is_never_on_battery() {
        let scratch = Scratch::new("sysfs-desktop");
        let tree = Tree(&scratch);
        assert!(!tree.sysfs().on_battery(), "no power_supply directory at all");
        fs::create_dir_all(scratch.join(POWER_SUPPLY)).expect("empty directory");
        assert!(!tree.sysfs().on_battery(), "an empty power_supply directory");
        tree.supply("AC", &[("type", "Mains\n"), ("online", "0\n")]);
        assert!(!tree.sysfs().on_battery(), "a mains supply that is not online, with no battery");
    }

    #[test]
    fn a_laptop_is_on_battery_exactly_when_no_supply_is_online() {
        let scratch = Scratch::new("sysfs-laptop");
        let tree = Tree(&scratch);
        tree.supply("BAT0", &[("type", "Battery\n"), ("status", "Discharging\n"), ("scope", "System\n")]);
        tree.supply("AC", &[("type", "Mains\n"), ("online", "0\n")]);
        assert!(tree.sysfs().on_battery());
        tree.supply("AC", &[("online", "1\n")]);
        assert!(!tree.sysfs().on_battery(), "mains online");
        tree.supply("AC", &[("online", "0\n")]);
        tree.supply("ucsi-source-psy-1", &[("type", "USB\n"), ("online", "1\n")]);
        assert!(!tree.sysfs().on_battery(), "a USB supply online");
        tree.supply("ucsi-source-psy-1", &[("type", "USB_PD\n"), ("online", "0\n")]);
        assert!(tree.sysfs().on_battery(), "a USB-PD supply that is not online");
        for kind in ["USB_PD", "Wireless", "BrickID"] {
            tree.supply("wireless", &[("type", kind), ("online", "1"), ("scope", "System")]);
            assert!(!tree.sysfs().on_battery(), "{kind} online");
            tree.supply("wireless", &[("scope", "Device")]);
            assert!(tree.sysfs().on_battery(), "peripheral {kind} does not power the system");
            tree.supply("wireless", &[("scope", "System"), ("online", "0")]);
            assert!(tree.sysfs().on_battery(), "{kind} offline");
        }
    }

    #[test]
    fn a_laptop_with_a_battery_and_no_supply_files_is_on_battery() {
        let scratch = Scratch::new("sysfs-battery-only");
        let tree = Tree(&scratch);
        tree.supply("BAT1", &[("type", "Battery\n")]);
        assert!(tree.sysfs().on_battery());
    }

    #[test]
    fn a_peripheral_battery_or_a_missing_one_does_not_make_a_desktop_a_laptop() {
        let scratch = Scratch::new("sysfs-peripheral");
        let tree = Tree(&scratch);
        tree.supply("AC", &[("type", "Mains\n"), ("online", "0\n")]);
        // Real HID batteries are named after the device address (`hid-<addr>-battery`, colons included); the fixture
        // drops the colons, which are not valid in a Windows path, since only the files inside are read.
        tree.supply("hid-aabb-battery", &[("type", "Battery\n"), ("scope", "Device\n"), ("status", "Discharging\n")]);
        assert!(!tree.sysfs().on_battery(), "a wireless mouse battery");
        tree.supply("BAT0", &[("type", "Battery\n"), ("present", "0\n")]);
        assert!(!tree.sysfs().on_battery(), "a battery bay that is empty");
        tree.supply("BAT0", &[("present", "1\n")]);
        assert!(tree.sysfs().on_battery(), "the battery is back and the mains are off");
    }

    #[test]
    fn a_ups_is_not_a_supply_and_not_a_battery() {
        let scratch = Scratch::new("sysfs-ups");
        let tree = Tree(&scratch);
        tree.supply("ups", &[("type", "UPS\n"), ("online", "1\n")]);
        assert!(!tree.sysfs().on_battery());
        tree.supply("BAT0", &[("type", "Battery\n")]);
        assert!(tree.sysfs().on_battery(), "a UPS online does not count as the computer's own mains");
    }

    #[test]
    fn every_kernel_input_type_counts_as_external_power_and_a_ups_does_not() {
        for (kind, external) in [
            ("Mains", true),
            ("USB", true),
            ("USB_C", true),
            ("USB_PD", true),
            ("USB_PD_DRP", true),
            ("Wireless", true),
            ("BrickID", true),
            ("UPS", false),
            ("Battery", false),
            ("Unknown", false),
        ] {
            assert_eq!(is_external_supply(kind), external, "{kind}");
        }
    }

    #[test]
    fn only_the_low_power_profile_is_power_saver() {
        let scratch = Scratch::new("sysfs-profile");
        let tree = Tree(&scratch);
        assert!(!tree.sysfs().power_saver(), "no platform profile");
        for (profile, saver) in
            [("low-power\n", true), ("balanced\n", false), ("performance\n", false), ("quiet\n", false)]
        {
            tree.file(PLATFORM_PROFILE, profile);
            assert_eq!(tree.sysfs().power_saver(), saver, "{profile:?}");
        }
    }
}
