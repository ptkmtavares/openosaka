//! GPU power from the driver's own `hwmon` files, then from `nvidia-smi` when it is installed.
//!
//! No vendor is assumed. For each card under `/sys/class/drm/card*/device/hwmon/hwmon*`:
//!
//! - `power1_average` (or `power1_input`), in microwatts, read at every sample: amdgpu, and any driver that reports
//!   power. The average is preferred, it is the driver's own smoothing over its window.
//! - `energy1_input`, a cumulative count in microjoules, whose delta over the run gives the mean power: the Intel
//!   discrete cards (`xe`, `i915`). Its peak is unknown.
//!
//! `nvidia-smi` is the last source, for the NVIDIA proprietary driver (no hwmon power file): it runs once for the whole
//! measurement in its loop mode (`-lms`), printing one line per GPU per interval, and a reader thread hands the lines
//! over. One long-lived child costs less, and disturbs the GPU less, than a new `nvidia-smi` per sample. It is optional:
//! a machine without the binary simply has no such source. A machine with none of the three has no GPU figure, which is
//! not a fault (an integrated GPU draws inside the CPU package and a software adapter on the CPU: see `Report`).

use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread::{self, JoinHandle},
    time::Duration,
};

use super::{Unavailable, rapl::wrapped_delta};

/// Microwatts in a watt: the unit of the `hwmon` `power1_*` files.
const MICROWATTS: f64 = 1_000_000.0;

/// Microjoules in a joule: the unit of the `hwmon` `energy1_input` file.
const MICROJOULES: f64 = 1_000_000.0;

/// The `hwmon` power files in the order of preference: the average over the driver's window, then the instant value.
const HWMON_POWER_FILES: [&str; 2] = ["power1_average", "power1_input"];

/// The `hwmon` cumulative energy file of the drivers that report energy instead of power.
const HWMON_ENERGY_FILE: &str = "energy1_input";

/// The `nvidia-smi` query: one `index, name, watts` line per GPU. `power.draw` is `[N/A]` where the board does not report it.
const SMI_QUERY: &str = "--query-gpu=index,name,power.draw";

/// What `nvidia-smi` prints: CSV without header or units, so the watts are a bare number.
const SMI_FORMAT: &str = "--format=csv,noheader,nounits";

/// The mean, peak and count of the power readings of one device.
#[derive(Clone, Debug, Default, PartialEq)]
struct Stats {
    sum: f64,
    max: f64,
    count: u64,
}

impl Stats {
    fn add(&mut self, watts: f64) {
        self.sum += watts;
        self.max = self.max.max(watts);
        self.count += 1;
    }

    fn mean(&self) -> f64 {
        self.sum / self.count as f64
    }
}

/// The power of one GPU over a run.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DeviceFigure {
    pub(super) name: String,
    pub(super) mean_watts: f64,
    /// The highest reading; `None` for an energy counter, which only gives the mean.
    pub(super) max_watts: Option<f64>,
    pub(super) samples: u64,
}

/// A `hwmon` power file, read in microwatts at every sample.
struct PowerFile {
    name: String,
    path: PathBuf,
    stats: Stats,
}

/// A `hwmon` energy counter, in microjoules.
struct EnergyFile {
    name: String,
    path: PathBuf,
    last_uj: u64,
    total_uj: u64,
    readings: u64,
}

/// A running `nvidia-smi` loop and what it printed.
struct Smi {
    child: Child,
    readings: mpsc::Receiver<(u32, String, f64)>,
    reader: Option<JoinHandle<()>>,
    /// Per GPU index: its name and its readings.
    devices: BTreeMap<u32, (String, Stats)>,
}

/// The GPU power sources of this machine.
pub(super) struct Gpu {
    power: Vec<PowerFile>,
    energy: Vec<EnergyFile>,
    smi: Option<Smi>,
}

/// One line of the `nvidia-smi` query: `0, Example GPU, 29.76`. `None` for a line without a number (`[N/A]`,
/// `[Not Supported]`), which is how a board that does not report its power answers.
pub(super) fn parse_smi_line(line: &str) -> Option<(u32, String, f64)> {
    let mut fields = line.split(',');
    let index = fields.next()?.trim().parse().ok()?;
    let mut rest: Vec<&str> = fields.collect();
    let watts: f64 = rest.pop()?.trim().parse().ok()?;
    // A name never has a comma in practice; if one does, it is kept whole.
    let name = rest.join(",").trim().to_owned();
    (watts.is_finite() && watts >= 0.0 && !name.is_empty()).then_some((index, name, watts))
}

/// A `hwmon` file's whole-number value.
fn read_u64(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// The `hwmon` sources of the cards under `drm` (`/sys/class/drm`): power files and energy counters.
fn hwmon_sources(drm: &Path) -> (Vec<PowerFile>, Vec<EnergyFile>) {
    let (mut power, mut energy) = (Vec::new(), Vec::new());
    let Ok(cards) = fs::read_dir(drm) else { return (power, energy) };
    let mut cards: Vec<PathBuf> = cards
        .filter_map(Result::ok)
        .filter(|entry| {
            // `card1` is a GPU; `card1-DP-1` is one of its connectors.
            entry
                .file_name()
                .to_string_lossy()
                .strip_prefix("card")
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
        })
        .map(|entry| entry.path())
        .collect();
    cards.sort();
    for card in cards {
        let Ok(monitors) = fs::read_dir(card.join("device/hwmon")) else { continue };
        let mut monitors: Vec<PathBuf> = monitors.filter_map(Result::ok).map(|entry| entry.path()).collect();
        monitors.sort();
        for monitor in monitors {
            let driver =
                fs::read_to_string(monitor.join("name")).map(|name| name.trim().to_owned()).unwrap_or_default();
            let name = format!("{driver} {} (hwmon)", card.file_name().unwrap_or_default().to_string_lossy());
            let name = name.trim_start().to_owned();
            if let Some(path) =
                HWMON_POWER_FILES.iter().map(|file| monitor.join(file)).find(|path| read_u64(path).is_some())
            {
                power.push(PowerFile { name, path, stats: Stats::default() });
            } else if let Some(last_uj) = read_u64(&monitor.join(HWMON_ENERGY_FILE)) {
                energy.push(EnergyFile {
                    name,
                    path: monitor.join(HWMON_ENERGY_FILE),
                    last_uj,
                    total_uj: 0,
                    readings: 0,
                });
            }
        }
    }
    (power, energy)
}

impl Smi {
    /// Starts `program` (`nvidia-smi`) printing every `interval`; the error says why it did not start (the binary is
    /// not installed on a machine without an NVIDIA GPU).
    fn start(program: &OsStr, interval: Duration) -> Result<Self, String> {
        let millis = interval.as_millis().max(1);
        let mut child = Command::new(program)
            .args([SMI_QUERY, SMI_FORMAT, "-lms", &millis.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())?;
        let (sender, readings) = mpsc::channel();
        let Some(stdout) = child.stdout.take() else {
            drop(child.kill());
            drop(child.wait());
            return Err("no output pipe".to_owned());
        };
        let reader = thread::Builder::new().name("openosaka-power-smi".into()).spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(reading) = parse_smi_line(&line)
                    && sender.send(reading).is_err()
                {
                    break;
                }
            }
        });
        // Whatever happens next, dropping `smi` stops the child.
        let mut smi = Self { child, readings, reader: None, devices: BTreeMap::new() };
        match reader {
            Ok(reader) => {
                smi.reader = Some(reader);
                Ok(smi)
            }
            Err(error) => Err(error.to_string()),
        }
    }

    /// Moves what the reader has received into the per-GPU readings.
    fn drain(&mut self) {
        for (index, name, watts) in self.readings.try_iter() {
            self.devices.entry(index).or_insert_with(|| (name, Stats::default())).1.add(watts);
        }
    }

    /// Ends the loop and takes the last readings.
    fn stop(&mut self) {
        // A child that already exited makes `kill` an error; either way `wait` reaps it and its pipe closes.
        drop(self.child.kill());
        drop(self.child.wait());
        if let Some(reader) = self.reader.take() {
            drop(reader.join());
        }
        self.drain();
    }
}

impl Drop for Smi {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

impl Gpu {
    /// Finds the power sources: the `hwmon` files under `drm`, then `nvidia-smi` printing every `interval` when
    /// `smi` names the program (a test leaves it out, or points it at a fixture, so that the machine's own driver is not
    /// part of the result). With no source the error says what was looked for.
    pub(super) fn open(drm: &Path, smi: Option<&OsStr>, interval: Duration) -> Result<Self, Unavailable> {
        let (power, energy) = hwmon_sources(drm);
        let smi = smi.map(|program| Smi::start(program, interval));
        if power.is_empty() && energy.is_empty() && !matches!(smi, Some(Ok(_))) {
            let smi_text = match &smi {
                Some(Err(error)) => format!("nvidia-smi did not start ({error})"),
                _ => "nvidia-smi is not used".to_owned(),
            };
            return Err(Unavailable(format!(
                "no GPU power sensor: no hwmon power1_average, power1_input or energy1_input under {}/card*/device/hwmon, and {smi_text}",
                drm.display()
            )));
        }
        Ok(Self { power, energy, smi: smi.and_then(Result::ok) })
    }

    /// Reads the `hwmon` files and takes what `nvidia-smi` has printed since the last sample.
    pub(super) fn sample(&mut self) {
        for file in &mut self.power {
            if let Some(microwatts) = read_u64(&file.path) {
                file.stats.add(microwatts as f64 / MICROWATTS);
            }
        }
        for file in &mut self.energy {
            if let Some(now) = read_u64(&file.path) {
                // The counter's range is unknown: a decrease adds nothing.
                file.total_uj += wrapped_delta(file.last_uj, now, 0);
                file.last_uj = now;
                file.readings += 1;
            }
        }
        if let Some(smi) = self.smi.as_mut() {
            smi.drain();
        }
    }

    /// The power of every GPU that reported any over a run of `seconds`.
    pub(super) fn finish(mut self, seconds: f64) -> Result<Vec<DeviceFigure>, Unavailable> {
        if let Some(smi) = self.smi.as_mut() {
            smi.stop();
        }
        let sampled = |name: &str, stats: &Stats| DeviceFigure {
            name: name.to_owned(),
            mean_watts: stats.mean(),
            max_watts: Some(stats.max),
            samples: stats.count,
        };
        let mut figures: Vec<DeviceFigure> = self
            .power
            .iter()
            .filter(|file| file.stats.count > 0)
            .map(|file| sampled(&file.name, &file.stats))
            .collect();
        figures.extend(self.energy.iter().filter(|file| file.readings > 0 && seconds > 0.0).map(|file| DeviceFigure {
            name: file.name.clone(),
            mean_watts: file.total_uj as f64 / MICROJOULES / seconds,
            max_watts: None,
            samples: file.readings,
        }));
        if let Some(smi) = &self.smi {
            figures.extend(
                smi.devices
                    .iter()
                    .map(|(index, (name, stats))| sampled(&format!("{name} (nvidia-smi {index})"), stats)),
            );
        }
        if figures.is_empty() {
            return Err(Unavailable(
                "no GPU power reading: no hwmon file answered and nvidia-smi printed no watts (a board without power reporting prints [N/A])"
                    .to_owned(),
            ));
        }
        Ok(figures)
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use openosaka_testkit::Scratch;

    use super::*;

    const INTERVAL: Duration = Duration::from_millis(50);

    #[test]
    fn smi_lines_give_index_name_and_watts_or_nothing() {
        assert_eq!(parse_smi_line("0, Example GPU, 29.76"), Some((0, "Example GPU".to_owned(), 29.76)));
        assert_eq!(parse_smi_line("1, Tesla T4, 70"), Some((1, "Tesla T4".to_owned(), 70.0)));
        assert_eq!(parse_smi_line("0, Example GPU, [N/A]"), None);
        assert_eq!(parse_smi_line("0, Board, [Not Supported]"), None);
        assert_eq!(parse_smi_line("0, Board, NaN"), None);
        assert_eq!(parse_smi_line("0, Board, -3"), None);
        assert_eq!(parse_smi_line("not a reading"), None);
        assert_eq!(parse_smi_line(""), None);
    }

    /// A drm tree with a connector entry and a card without hwmon, and `card1` holding one `hwmon3` with `files`.
    fn drm(scratch: &Scratch, driver: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = scratch.join("drm");
        fs::create_dir_all(root.join("card1-DP-1/device/hwmon/hwmon9")).unwrap();
        fs::write(root.join("card1-DP-1/device/hwmon/hwmon9/power1_average"), "999000000\n").unwrap();
        fs::create_dir_all(root.join("card0/device")).unwrap();
        let monitor = root.join("card1/device/hwmon/hwmon3");
        fs::create_dir_all(&monitor).unwrap();
        fs::write(monitor.join("name"), format!("{driver}\n")).unwrap();
        for (file, value) in files {
            fs::write(monitor.join(file), format!("{value}\n")).unwrap();
        }
        root
    }

    #[test]
    fn an_amdgpu_card_reports_its_average_power_in_microwatts() {
        let scratch = Scratch::new("gpu-amdgpu");
        let root = drm(&scratch, "amdgpu", &[("power1_average", "42500000"), ("power1_input", "1")]);
        let mut gpu = Gpu::open(&root, None, INTERVAL).unwrap();
        assert_eq!((gpu.power.len(), gpu.energy.len()), (1, 0), "connectors and cards without hwmon are not GPUs");
        gpu.sample();
        fs::write(root.join("card1/device/hwmon/hwmon3/power1_average"), "57500000\n").unwrap();
        gpu.sample();
        let figures = gpu.finish(2.0).unwrap();
        assert_eq!(
            figures,
            [DeviceFigure { name: "amdgpu card1 (hwmon)".into(), mean_watts: 50.0, max_watts: Some(57.5), samples: 2 }]
        );
    }

    #[test]
    fn a_driver_with_only_the_instant_value_uses_it() {
        let scratch = Scratch::new("gpu-instant");
        let root = drm(&scratch, "amdgpu", &[("power1_input", "8000000")]);
        let mut gpu = Gpu::open(&root, None, INTERVAL).unwrap();
        gpu.sample();
        assert_eq!(gpu.finish(1.0).unwrap()[0].mean_watts, 8.0);
    }

    #[test]
    fn an_intel_card_reports_the_mean_power_from_its_energy_counter() {
        let scratch = Scratch::new("gpu-intel");
        let root = drm(&scratch, "xe", &[("energy1_input", "5000000")]);
        let mut gpu = Gpu::open(&root, None, INTERVAL).unwrap();
        let counter = root.join("card1/device/hwmon/hwmon3/energy1_input");
        fs::write(&counter, "35000000\n").unwrap();
        gpu.sample();
        fs::write(&counter, "65000000\n").unwrap();
        gpu.sample();
        // 60 J over 4 s; the peak of a counter is unknown.
        let figures = gpu.finish(4.0).unwrap();
        assert_eq!(
            figures,
            [DeviceFigure { name: "xe card1 (hwmon)".into(), mean_watts: 15.0, max_watts: None, samples: 2 }]
        );
    }

    #[test]
    fn a_machine_without_any_sensor_or_nvidia_smi_has_no_gpu_figure_and_says_why() {
        let scratch = Scratch::new("gpu-none");
        // An integrated GPU: a card with no hwmon power file at all.
        let root = scratch.join("drm");
        fs::create_dir_all(root.join("card0/device")).unwrap();
        let absent = OsString::from(scratch.join("no-such-nvidia-smi"));
        let error = Gpu::open(&root, Some(&absent), INTERVAL).err().unwrap();
        assert!(error.0.contains("no GPU power sensor") && error.0.contains("nvidia-smi did not start"), "{}", error.0);
        let error = Gpu::open(&scratch.join("no-drm"), None, INTERVAL).err().unwrap();
        assert!(error.0.contains("nvidia-smi is not used"), "{}", error.0);
    }

    #[test]
    fn a_missing_nvidia_smi_does_not_hide_the_hwmon_sensor() {
        let scratch = Scratch::new("gpu-no-smi");
        let root = drm(&scratch, "amdgpu", &[("power1_average", "10000000")]);
        let absent = OsString::from(scratch.join("no-such-nvidia-smi"));
        let mut gpu = Gpu::open(&root, Some(&absent), INTERVAL).unwrap();
        gpu.sample();
        assert_eq!(gpu.finish(1.0).unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn nvidia_smi_is_read_when_it_exists() {
        use std::os::unix::fs::PermissionsExt;

        // The script is executed right after being written: no other test may hold a descriptor that a fork copies.
        let scratch = Scratch::exclusive("gpu-smi");
        let program = scratch.join("nvidia-smi");
        fs::write(
            &program,
            "#!/bin/sh\nwhile true; do echo '0, Fake GPU, 25.0'; echo '1, Other GPU, [N/A]'; sleep 0.02; done\n",
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let mut gpu = Gpu::open(&scratch.join("no-drm"), Some(program.as_os_str()), INTERVAL).unwrap();
        // Sample until the reader thread has handed over a reading, polling instead of guessing a delay.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            gpu.sample();
            if gpu.smi.as_ref().is_some_and(|smi| !smi.devices.is_empty()) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "nvidia-smi printed nothing in 10 s");
            thread::sleep(Duration::from_millis(10));
        }
        let figures = gpu.finish(1.0).unwrap();
        assert_eq!(figures.len(), 1, "the board that prints [N/A] gives no reading: {figures:?}");
        assert_eq!((figures[0].name.as_str(), figures[0].mean_watts), ("Fake GPU (nvidia-smi 0)", 25.0));
        assert!(figures[0].samples >= 1);
    }

    #[test]
    fn readings_average_and_keep_the_peak() {
        let mut stats = Stats::default();
        for watts in [10.0, 30.0, 20.0] {
            stats.add(watts);
        }
        assert_eq!((stats.mean(), stats.max, stats.count), (20.0, 30.0, 3));
    }
}
