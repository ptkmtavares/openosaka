//! CPU energy from the Linux powercap tree (RAPL).
//!
//! Every directory of `/sys/class/powercap` with an `energy_uj` file is a zone: a cumulative counter in microjoules that
//! wraps at `max_energy_range_uj`. What a zone is comes from its `name` file, not from the directory name: `package-N`
//! is a CPU package (Intel and AMD both; AMD has had the same tree since kernel 5.8), `core`, `uncore` (the integrated
//! GPU, on Intel) and `dram` are subzones inside a package, and `psys` is the whole platform. The counters are summed
//! sample by sample ([`Zones::sample`]), so a wrap between two samples is counted once and a run longer than one wrap
//! period still adds up. Since 2020 most distributions make `energy_uj` root-only (a side-channel fix): that is
//! reported as unavailable with the hint to grant read access, never as a failure.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use super::Unavailable;

/// A zone whose `name` starts with this is a CPU package (`package-0`, `package-1`, ...) as the powercap documentation
/// names it; their energy sums to the CPU package power. The other zones are subzones or the platform (`psys`).
const PACKAGE_PREFIX: &str = "package";

/// Microjoules in a joule.
const MICROJOULES: f64 = 1_000_000.0;

/// One counter and what it has added up since the zones were opened.
struct Zone {
    name: String,
    energy: PathBuf,
    /// `max_energy_range_uj`: the value after which the counter returns to zero; 0 when the file is missing.
    range_uj: u64,
    last_uj: u64,
    total_uj: u64,
}

/// The readable RAPL zones of this machine.
pub(super) struct Zones(Vec<Zone>);

/// The energy one zone used since [`Zones::open`].
pub(super) struct ZoneEnergy {
    pub(super) name: String,
    /// Whether the zone is a CPU package.
    pub(super) package: bool,
    pub(super) joules: f64,
}

/// The energy a counter added going from `previous` to `now`, which has wrapped once when `now` is the smaller one.
/// With an unknown or impossible `range` (0, or below `previous`) a decrease adds nothing rather than a guess.
pub(super) fn wrapped_delta(previous: u64, now: u64, range: u64) -> u64 {
    if now >= previous {
        now - previous
    } else if range >= previous {
        range - previous + now
    } else {
        0
    }
}

/// A counter file's value.
fn read_u64(path: &Path) -> io::Result<u64> {
    fs::read_to_string(path)?.trim().parse().map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

impl Zones {
    /// The zones under `powercap` (`/sys/class/powercap`), each read once as the starting point of the run.
    pub(super) fn open(powercap: &Path) -> Result<Self, Unavailable> {
        let entries = fs::read_dir(powercap).map_err(|error| {
            Unavailable(format!(
                "no powercap tree at {}: {error} (CPU energy is read from Linux sysfs)",
                powercap.display()
            ))
        })?;
        // A zone is a directory with an `energy_uj` counter, whatever it is called: the kernel names them
        // `intel-rapl:N` for Intel and AMD alike, but the `name` file is what says what a zone is.
        let mut directories: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.join("energy_uj").exists())
            .collect();
        // The MSR zones (`intel-rapl:N`) before their MMIO twins (`intel-rapl-mmio:N`), which count the same energy.
        directories.sort_by_key(|path| {
            let directory = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            (directory.contains("mmio"), directory)
        });
        if directories.is_empty() {
            return Err(Unavailable(format!("no RAPL zones in {} (no CPU energy counters)", powercap.display())));
        }
        let mut zones: Vec<Zone> = Vec::new();
        let mut seen: Vec<(String, String)> = Vec::new();
        let mut denied = false;
        for directory in directories {
            let energy = directory.join("energy_uj");
            match read_u64(&energy) {
                Ok(last_uj) => {
                    let directory_name = directory.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    let name = fs::read_to_string(directory.join("name"))
                        .map_or_else(|_| directory_name.clone(), |name| name.trim().to_owned());
                    // `intel-rapl:0` and `intel-rapl-mmio:0` are the same domain: same id after the colon, same name.
                    let domain = directory_name.split_once(':').map_or(directory_name.clone(), |(_, id)| id.to_owned());
                    if seen.contains(&(domain.clone(), name.clone())) {
                        continue;
                    }
                    seen.push((domain, name.clone()));
                    let range_uj = read_u64(&directory.join("max_energy_range_uj")).unwrap_or(0);
                    zones.push(Zone { name, energy, range_uj, last_uj, total_uj: 0 });
                }
                Err(error) => denied |= error.kind() == io::ErrorKind::PermissionDenied,
            }
        }
        if !zones.is_empty() {
            return Ok(Self(zones));
        }
        Err(Unavailable(if denied {
            format!(
                "the RAPL counters are not readable (energy_uj is root-only on most distributions since 2020): grant \
                 read access, for example `sudo chmod a+r {}/*/energy_uj` (it resets at reboot)",
                powercap.display()
            )
        } else {
            format!("the RAPL zones in {} have no readable energy_uj", powercap.display())
        }))
    }

    /// Reads every counter and adds what it advanced since the last sample. A counter that fails to read keeps its
    /// previous value, so the next good read still adds the whole interval.
    pub(super) fn sample(&mut self) {
        for zone in &mut self.0 {
            if let Ok(now) = read_u64(&zone.energy) {
                zone.total_uj += wrapped_delta(zone.last_uj, now, zone.range_uj);
                zone.last_uj = now;
            }
        }
    }

    /// The energy each zone used since the zones were opened.
    pub(super) fn energy(&self) -> Vec<ZoneEnergy> {
        self.0
            .iter()
            .map(|zone| ZoneEnergy {
                name: zone.name.clone(),
                package: zone.name.starts_with(PACKAGE_PREFIX),
                joules: zone.total_uj as f64 / MICROJOULES,
            })
            .collect()
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use openosaka_testkit::Scratch;

    use super::*;

    /// A powercap tree with one zone per `(directory, name, energy_uj, max_energy_range_uj)`.
    fn tree(scratch: &Scratch, zones: &[(&str, &str, u64, u64)]) -> PathBuf {
        let root = scratch.join("powercap");
        for (directory, name, energy, range) in zones {
            let zone = root.join(directory);
            fs::create_dir_all(&zone).unwrap();
            fs::write(zone.join("name"), format!("{name}\n")).unwrap();
            fs::write(zone.join("energy_uj"), format!("{energy}\n")).unwrap();
            fs::write(zone.join("max_energy_range_uj"), format!("{range}\n")).unwrap();
        }
        root
    }

    fn set_energy(root: &Path, directory: &str, energy: u64) {
        fs::write(root.join(directory).join("energy_uj"), format!("{energy}\n")).unwrap();
    }

    #[test]
    fn a_counter_that_wraps_adds_the_energy_on_both_sides_of_the_wrap() {
        assert_eq!(wrapped_delta(100, 350, 1000), 250);
        assert_eq!(wrapped_delta(900, 50, 1000), 150, "100 to the top, 50 after the wrap");
        assert_eq!(wrapped_delta(5, 5, 1000), 0);
        assert_eq!(wrapped_delta(900, 50, 0), 0, "an unknown range adds nothing instead of a guess");
        assert_eq!(wrapped_delta(900, 50, 800), 0, "a range below the previous value is not a wrap");
    }

    #[test]
    fn zones_add_up_across_samples_and_a_wrap() {
        let scratch = Scratch::new("rapl-wrap");
        let root = tree(&scratch, &[("intel-rapl:0", "package-0", 900_000, 1_000_000)]);
        let mut zones = Zones::open(&root).unwrap();
        set_energy(&root, "intel-rapl:0", 400_000); // wrapped: 100 000 to the top, 400 000 after
        zones.sample();
        set_energy(&root, "intel-rapl:0", 650_000);
        zones.sample();
        let energy = zones.energy();
        assert_eq!(energy.len(), 1);
        assert!(energy[0].package && energy[0].name == "package-0");
        assert!((energy[0].joules - 0.75).abs() < 1e-9, "{}", energy[0].joules);
    }

    #[test]
    fn only_rapl_zones_count_and_subzones_are_not_packages() {
        let scratch = Scratch::new("rapl-zones");
        let root = tree(
            &scratch,
            &[
                ("intel-rapl:0", "package-0", 10, 1000),
                ("intel-rapl:0:0", "core", 5, 1000),
                ("intel-rapl:1", "psys", 20, 1000),
                ("intel-rapl-mmio:0", "package-0", 99, 1000),
            ],
        );
        // The control type has a name and no counter: it is not a zone.
        fs::create_dir_all(root.join("intel-rapl")).unwrap();
        fs::write(root.join("intel-rapl/name"), "ignored\n").unwrap();
        let mut zones = Zones::open(&root).unwrap();
        for (directory, energy) in
            [("intel-rapl:0", 1_000_010), ("intel-rapl:0:0", 500_005), ("intel-rapl:1", 2_000_020)]
        {
            set_energy(&root, directory, energy);
        }
        zones.sample();
        let figures: Vec<(String, bool, f64)> =
            zones.energy().into_iter().map(|zone| (zone.name, zone.package, zone.joules)).collect();
        assert_eq!(
            figures.iter().map(|(name, package, _)| (name.as_str(), *package)).collect::<Vec<_>>(),
            [("package-0", true), ("core", false), ("psys", false)]
        );
    }

    #[test]
    fn zones_are_found_by_their_name_file_whatever_the_directory_is_called() {
        let scratch = Scratch::new("rapl-by-name");
        // The names an AMD kernel gives (`package-0`, `core`) in directories that do not look like Intel's.
        let root = tree(&scratch, &[("amd-pkg0", "package-0", 10, 1000), ("amd-core0", "core", 5, 1000)]);
        let mut zones = Zones::open(&root).unwrap();
        set_energy(&root, "amd-pkg0", 2_000_010);
        set_energy(&root, "amd-core0", 1_000_005);
        zones.sample();
        let energy = zones.energy();
        assert_eq!(
            energy.iter().map(|zone| (zone.name.as_str(), zone.package)).collect::<Vec<_>>(),
            [("core", false), ("package-0", true)]
        );
        let package = energy.iter().find(|zone| zone.package).unwrap();
        assert!((package.joules - 2.0).abs() < 1e-9);
    }

    #[test]
    fn a_missing_tree_or_empty_tree_is_unavailable_not_an_error() {
        let scratch = Scratch::new("rapl-missing");
        let missing = Zones::open(&scratch.join("nowhere")).err().unwrap();
        assert!(missing.0.contains("no powercap tree"), "{}", missing.0);
        fs::create_dir_all(scratch.join("empty")).unwrap();
        let empty = Zones::open(&scratch.join("empty")).err().unwrap();
        assert!(empty.0.contains("no RAPL zones"), "{}", empty.0);
    }

    #[cfg(unix)]
    #[test]
    fn a_root_only_counter_says_how_to_grant_read_access() {
        use std::os::unix::fs::PermissionsExt;

        let scratch = Scratch::new("rapl-denied");
        let root = tree(&scratch, &[("intel-rapl:0", "package-0", 10, 1000)]);
        let counter = root.join("intel-rapl:0/energy_uj");
        fs::set_permissions(&counter, fs::Permissions::from_mode(0o000)).unwrap();
        match Zones::open(&root) {
            Err(unavailable) => assert!(
                unavailable.0.contains("not readable") && unavailable.0.contains("chmod a+r"),
                "{}",
                unavailable.0
            ),
            // The test runs as root, which reads any file: the counter is simply readable.
            Ok(zones) => assert_eq!(zones.energy().len(), 1),
        }
    }
}
