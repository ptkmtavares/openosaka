//! The native tray menu shared by the game window and wallpaper.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(windows)]
use windows as platform;

use std::{io, path::PathBuf, process::Command, thread};

/// Which controls and title the icon exposes.
#[derive(Clone, Copy)]
pub enum Frontend {
    /// A normal game window that can be raised.
    Game,
    /// A wallpaper whose only window belongs to the desktop.
    Wallpaper,
}

/// One place in the menu, top to bottom.
#[derive(Clone, Copy)]
enum Slot {
    Entry(&'static str, Entry),
    /// The submenu of speeds, when the frontend has speeds to offer.
    Speed,
    /// A checkable entry that pauses the wallpaper until it is cleared.
    Pause(&'static str),
}

impl Frontend {
    const fn title(self) -> &'static str {
        match self {
            Self::Game => "OpenOsaka",
            Self::Wallpaper => "OpenOsaka Wallpaper",
        }
    }

    const fn slots(self) -> &'static [Slot] {
        match self {
            Self::Game => &[
                Slot::Entry("Show Window", Entry::Show),
                Slot::Speed,
                Slot::Entry("Switch to Wallpaper", Entry::Switch),
                Slot::Entry("Open Saves Folder", Entry::OpenSaves),
                Slot::Entry("Open Reports Folder", Entry::OpenReports),
                Slot::Entry("Open Mods Folder", Entry::OpenMods),
                Slot::Entry("Open Settings", Entry::Settings),
                Slot::Entry("Quit OpenOsaka", Entry::Quit),
            ],
            Self::Wallpaper => &[
                Slot::Speed,
                Slot::Entry("Switch to Window", Entry::Switch),
                Slot::Entry("Open Saves Folder", Entry::OpenSaves),
                Slot::Entry("Open Reports Folder", Entry::OpenReports),
                Slot::Entry("Open Mods Folder", Entry::OpenMods),
                Slot::Entry("Open Settings", Entry::Settings),
                Slot::Pause("Pause Wallpaper"),
                Slot::Entry("Quit Wallpaper", Entry::Quit),
            ],
        }
    }
}

/// An action that the owning frontend applies on its event loop.
#[derive(Clone, Copy)]
pub enum Action {
    /// Restore and request focus for the game window.
    Show,
    /// Save and close this frontend, then open the other one.
    Switch,
    /// Leave through the normal shutdown path, saving if persistence is enabled.
    Quit,
    /// Run the game at this speed, in thousandths of the original's (`1000` is the original's). The frontend sets it and
    /// calls [`Tray::set_speed`], so a platform that does not mark the choice itself shows it.
    Speed(u32),
    /// Pause Wallpaper was checked (`true`) or cleared. The tray keeps the mark; only the wallpaper offers it.
    Pause(bool),
}

/// An entry of the menu that does one thing; the speeds are chosen from their own submenu ([`Pick::Speed`]).
#[derive(Clone, Copy)]
enum Entry {
    Show,
    Switch,
    Settings,
    OpenSaves,
    OpenReports,
    OpenMods,
    Quit,
}

/// What a click on the menu chose.
#[derive(Clone, Copy)]
enum Pick {
    Entry(Entry),
    /// A speed of the Speed submenu, in thousandths of the original's.
    Speed(u32),
    /// Pause Wallpaper was checked or cleared.
    Pause(bool),
}

/// The speeds of the Speed submenu and the one that runs now, in thousandths of the original's speed.
#[derive(Clone, Debug)]
pub struct SpeedMenu {
    /// The speeds to offer (`game.speed_presets`).
    pub presets: Vec<u32>,
    /// The speed that runs now; it is offered too when it is not a preset (`game.speed`).
    pub current: u32,
}

impl SpeedMenu {
    /// The speeds offered, ascending and without repeats.
    fn options(&self) -> Vec<u32> {
        let mut options = self.presets.clone();
        options.push(self.current);
        options.sort_unstable();
        options.dedup();
        options
    }
}

/// What the tray offers and where its folders and file are.
pub struct Options {
    /// Whether the icon is added at all (`app.tray`).
    pub enabled: bool,
    /// The frontend that owns the icon.
    pub frontend: Frontend,
    /// The settings file the Open Settings entry opens; the entry is off without it.
    pub settings: Option<PathBuf>,
    /// The folder of the saves the Open Saves Folder entry opens; the entry is off without it (persistence is off).
    pub saves_dir: Option<PathBuf>,
    /// The folder of the bug-report zips the Open Reports Folder entry opens; the entry is off without it.
    pub reports_dir: Option<PathBuf>,
    /// The folder of installed mods the Open Mods Folder entry opens; the entry is off without it.
    pub mods_dir: Option<PathBuf>,
    /// Whether the other frontend can be started.
    pub switch_available: bool,
    /// The speeds to offer; none when the frontend runs at one speed (original pacing).
    pub speed: Option<SpeedMenu>,
}

#[derive(Clone, Copy)]
struct Available {
    settings: bool,
    saves: bool,
    reports: bool,
    mods: bool,
    switch: bool,
}

impl Available {
    const fn allows(self, entry: Entry) -> bool {
        match entry {
            Entry::Settings => self.settings,
            Entry::OpenSaves => self.saves,
            Entry::OpenReports => self.reports,
            Entry::OpenMods => self.mods,
            Entry::Switch => self.switch,
            Entry::Show | Entry::Quit => true,
        }
    }
}

type Dispatch = Box<dyn Fn(Pick) + Send + Sync>;

/// Keeps the icon registered until dropped. Create and drop it on the frontend's event loop thread.
pub struct Tray {
    native: platform::NativeTray,
}

impl Tray {
    /// Adds the icon when enabled. Logs a warning if the icon cannot be created, without changing how the frontend runs.
    /// `dispatch` may run on a platform worker, so it must hand actions off to the frontend rather than handle them there.
    pub fn start(options: Options, dispatch: impl Fn(Action) + Send + Sync + 'static) -> Option<Self> {
        let Options { enabled, frontend, settings, saves_dir, reports_dir, mods_dir, switch_available, speed } =
            options;
        if !enabled {
            return None;
        }
        let absolute = |path: Option<PathBuf>| {
            path.and_then(|path| match std::path::absolute(&path) {
                Ok(absolute) => Some(absolute),
                Err(error) => {
                    tracing::warn!(target: "openosaka::window", event = "window.warning", detail = %format_args!("cannot resolve {}: {error}", path.display()));
                    None
                }
            })
        };
        let (settings, saves_dir, reports_dir, mods_dir) =
            (absolute(settings), absolute(saves_dir), absolute(reports_dir), absolute(mods_dir));
        let available = Available {
            settings: settings.is_some(),
            saves: saves_dir.is_some(),
            reports: reports_dir.is_some(),
            mods: mods_dir.is_some(),
            switch: switch_available,
        };
        let on_pick: Dispatch = Box::new(move |pick| match pick {
            Pick::Entry(entry) if !available.allows(entry) => {}
            Pick::Entry(Entry::Show) => dispatch(Action::Show),
            Pick::Entry(Entry::Switch) => dispatch(Action::Switch),
            Pick::Entry(Entry::Quit) => dispatch(Action::Quit),
            Pick::Speed(milli) => dispatch(Action::Speed(milli)),
            Pick::Pause(on) => dispatch(Action::Pause(on)),
            Pick::Entry(Entry::Settings) => open_in_background(settings.as_deref(), false),
            Pick::Entry(Entry::OpenSaves) => open_in_background(saves_dir.as_deref(), true),
            Pick::Entry(Entry::OpenReports) => open_in_background(reports_dir.as_deref(), true),
            Pick::Entry(Entry::OpenMods) => open_in_background(mods_dir.as_deref(), true),
        });
        match platform::NativeTray::new(frontend, available, speed, on_pick) {
            Ok(native) => Some(Self { native }),
            Err(error) => {
                tracing::warn!(target: "openosaka::window", event = "window.warning", detail = %format_args!("cannot create the OpenOsaka system tray: {error}"));
                None
            }
        }
    }

    /// Marks an offered `milli` as the running speed; an unoffered speed leaves no item checked.
    pub fn set_speed(&self, milli: u32) {
        self.native.set_speed(milli);
    }
}

/// Opens the file, or the folder (made first: the reports folder does not exist before the first report), with the
/// desktop's own opener, without waiting for it.
fn open_in_background(path: Option<&std::path::Path>, folder: bool) {
    let Some(path) = path else { return };
    if let Err(error) = open(path.to_path_buf(), folder) {
        tracing::warn!(target: "openosaka::window", event = "window.warning", detail = %format_args!("cannot open {}: {error}", path.display()));
    }
}

/// Spawns the thread that makes the folder if needed and runs the opener: the tray's callback never waits on the disk.
fn open(path: PathBuf, folder: bool) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    let program = "xdg-open";
    #[cfg(windows)]
    let program = "explorer.exe";
    thread::Builder::new().name("openosaka-opener".into()).spawn(move || {
        if folder && let Err(error) = std::fs::create_dir_all(&path) {
            tracing::warn!(target: "openosaka::window", event = "window.warning", detail = %format_args!("cannot create {}: {error}", path.display()));
            return;
        }
        match Command::new(program).arg(&path).status() {
            Err(error) => tracing::warn!(target: "openosaka::window", event = "window.warning", detail = %format_args!("opening {} with {program}: {error}", path.display())),
            #[cfg(target_os = "linux")]
            Ok(status) if !status.success() => {
                tracing::warn!(target: "openosaka::window", event = "window.warning", detail = %format_args!("opening {} with {program}: {status}", path.display()))
            }
            Ok(_) => {}
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_frontend_offers_the_expected_menu_entries() {
        for (frontend, expected) in [
            (
                Frontend::Game,
                &[
                    "Show Window",
                    "Speed",
                    "Switch to Wallpaper",
                    "Open Saves Folder",
                    "Open Reports Folder",
                    "Open Mods Folder",
                    "Open Settings",
                    "Quit OpenOsaka",
                ][..],
            ),
            (
                Frontend::Wallpaper,
                &[
                    "Speed",
                    "Switch to Window",
                    "Open Saves Folder",
                    "Open Reports Folder",
                    "Open Mods Folder",
                    "Open Settings",
                    "Pause Wallpaper",
                    "Quit Wallpaper",
                ][..],
            ),
        ] {
            let labels: Vec<_> = frontend
                .slots()
                .iter()
                .map(|slot| match slot {
                    Slot::Entry(label, _) | Slot::Pause(label) => *label,
                    Slot::Speed => "Speed",
                })
                .collect();
            assert_eq!(labels, expected);
        }
        let unavailable = Available { settings: false, saves: false, reports: false, mods: false, switch: false };
        for entry in [Entry::Settings, Entry::OpenSaves, Entry::OpenReports, Entry::OpenMods, Entry::Switch] {
            assert!(!unavailable.allows(entry));
        }
        assert!(unavailable.allows(Entry::Show));
        assert!(unavailable.allows(Entry::Quit));
    }

    #[test]
    fn the_speed_menu_offers_the_presets_and_a_custom_current_speed_in_order() {
        // (presets, current, offered)
        const CASES: &[(&[u32], u32, &[u32])] = &[
            (&[500, 1000, 2000], 1000, &[500, 1000, 2000]),
            (&[2000, 500, 1000], 1500, &[500, 1000, 1500, 2000]),
            (&[], 1000, &[1000]),
        ];
        for (presets, current, offered) in CASES {
            let menu = SpeedMenu { presets: presets.to_vec(), current: *current };
            assert_eq!(menu.options(), offered.to_vec(), "{presets:?} at {current}");
        }
    }
}
