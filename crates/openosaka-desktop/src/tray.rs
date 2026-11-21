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

impl Frontend {
    const fn title(self) -> &'static str {
        match self {
            Self::Game => "OpenOsaka",
            Self::Wallpaper => "OpenOsaka Wallpaper",
        }
    }

    const fn entries(self) -> &'static [(&'static str, Entry)] {
        match self {
            Self::Game => &[
                ("Show Window", Entry::Show),
                ("Switch to Wallpaper", Entry::Switch),
                ("Open Settings", Entry::Settings),
                ("Quit OpenOsaka", Entry::Quit),
            ],
            Self::Wallpaper => &[
                ("Switch to Window", Entry::Switch),
                ("Open Settings", Entry::Settings),
                ("Stop Wallpaper", Entry::Quit),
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
}

#[derive(Clone, Copy)]
enum Entry {
    Show,
    Switch,
    Settings,
    Quit,
}

#[derive(Clone, Copy)]
struct Available {
    settings: bool,
    switch: bool,
}

impl Available {
    const fn allows(self, entry: Entry) -> bool {
        match entry {
            Entry::Settings => self.settings,
            Entry::Switch => self.switch,
            Entry::Show | Entry::Quit => true,
        }
    }
}

type Dispatch = Box<dyn Fn(Entry) + Send + Sync>;

/// Keeps the icon registered until dropped. Create and drop it on the frontend's event loop thread.
pub struct Tray {
    _native: platform::NativeTray,
}

impl Tray {
    /// Adds the icon when enabled. If the shell has no tray, logs a warning without changing how the frontend runs.
    /// `dispatch` may run on a platform worker, so it must hand actions off to the frontend rather than handle them there.
    pub fn start(
        enabled: bool,
        frontend: Frontend,
        settings: Option<PathBuf>,
        switch_available: bool,
        dispatch: impl Fn(Action) + Send + Sync + 'static,
    ) -> Option<Self> {
        if !enabled {
            return None;
        }
        let settings = settings.and_then(|path| std::path::absolute(path).ok());
        let available = Available { settings: settings.is_some(), switch: switch_available };
        let on_entry: Dispatch = Box::new(move |entry| match entry {
            entry if !available.allows(entry) => {}
            Entry::Show => dispatch(Action::Show),
            Entry::Switch => dispatch(Action::Switch),
            Entry::Quit => dispatch(Action::Quit),
            Entry::Settings => {
                if let Some(path) = settings.as_ref()
                    && let Err(error) = open_settings(path.clone())
                {
                    eprintln!("warning: cannot open OpenOsaka settings: {error}");
                }
            }
        });
        match platform::NativeTray::new(frontend, available, on_entry) {
            Ok(native) => Some(Self { _native: native }),
            Err(error) => {
                eprintln!("warning: cannot create the OpenOsaka system tray: {error}");
                None
            }
        }
    }
}

fn open_settings(path: PathBuf) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    let program = "xdg-open";
    #[cfg(windows)]
    let program = "explorer.exe";
    thread::Builder::new().name("openosaka-settings-opener".into()).spawn(move || {
        match Command::new(program).arg(&path).status() {
            Err(error) => eprintln!("warning: opening {} with {program}: {error}", path.display()),
            #[cfg(target_os = "linux")]
            Ok(status) if !status.success() => {
                eprintln!("warning: opening {} with {program}: {status}", path.display())
            }
            Ok(_) => {}
        }
    })?;
    Ok(())
}
