//! Compare edits against the settings of a running frontend.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use toml::Value;

use crate::keys::{Key, keys};
use crate::{DEFAULT_AUDIO, DEFAULT_CAMERA_AUTO, DEFAULT_HIRAHIRA, Mode, Overrides, Settings};

#[derive(Clone, Copy, Debug)]
pub(crate) enum LiveKey {
    Camera,
    Hirahira,
    Sound,
    Volume,
    Speed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LiveValue {
    World(LiveChange),
    Speed(u32),
}

impl LiveKey {
    fn value(self, settings: &Settings) -> LiveValue {
        LiveValue::World(match self {
            Self::Camera => LiveChange::Camera(settings.game.camera_auto.unwrap_or(DEFAULT_CAMERA_AUTO)),
            Self::Hirahira => LiveChange::Hirahira(settings.game.hirahira.unwrap_or(DEFAULT_HIRAHIRA)),
            Self::Sound => LiveChange::Sound(settings.audio.enabled.unwrap_or(DEFAULT_AUDIO)),
            Self::Volume => LiveChange::Volume(settings.audio.volume),
            Self::Speed => return LiveValue::Speed(settings.game.speed_milli),
        })
    }
}

/// A resolved value that the runtime can apply without rebuilding the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveChange {
    /// Use the automatic camera.
    Camera(bool),
    /// Allow Hirahira outfits.
    Hirahira(bool),
    /// Enable the audio engine.
    Sound(bool),
    /// Master volume in percent.
    Volume(u8),
}

impl LiveChange {
    /// The setting's TOML key, including its section.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Camera(_) => "game.camera",
            Self::Hirahira(_) => "game.hirahira",
            Self::Sound(_) => "audio.enabled",
            Self::Volume(_) => "audio.volume",
        }
    }
}

impl fmt::Display for LiveChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Camera(auto) => f.write_str(if auto { "\"auto\"" } else { "\"manual\"" }),
            Self::Hirahira(on) | Self::Sound(on) => on.fmt(f),
            Self::Volume(percent) => percent.fmt(f),
        }
    }
}

/// Settings that can change without restarting a frontend.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Changes that must run on the world owner, between passes.
    pub world: Vec<LiveChange>,
    /// A new speed in thousandths, ordered with the frontend's other speed controls.
    pub speed: Option<u32>,
}

struct StartupKey {
    key: &'static Key,
    active: Option<Value>,
    pending: Option<Option<Value>>,
}

/// The last valid settings observed for a frontend, and the startup values still in effect.
pub struct Reload {
    path: PathBuf,
    overrides: Overrides,
    mode: Mode,
    live: Vec<(LiveKey, LiveValue)>,
    startup: Vec<StartupKey>,
    last_error: Option<String>,
}

impl Reload {
    /// Watch only the loaded file, using the same frontend and command-line overrides as the launch.
    pub fn new(settings: &Settings, overrides: Overrides, mode: Mode) -> Option<Self> {
        let path = settings.source.clone()?;
        let mut live = Vec::new();
        let mut startup = Vec::new();
        for key in keys().filter(|key| key.scope.reads(mode)) {
            match key.live_key() {
                Some(live_key) => live.push((live_key, live_key.value(settings))),
                None => startup.push(StartupKey { key, active: key.get(settings), pending: None }),
            }
        }
        Some(Self { path, overrides, mode, live, startup, last_error: None })
    }

    /// The settings file to observe, including after an editor replaces it in place.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Validate an edit before changing anything. A sound command that failed can be retried on this save.
    /// Reports invalid files and pending restarts on stderr.
    pub fn read(&mut self, retry_sound: bool) -> Changes {
        let next = Settings::load(Some(&self.path), Some(self.mode)).and_then(|settings| {
            settings.with_overrides(&self.overrides).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
        });
        let next = match next {
            Ok(next) => next,
            Err(error) => {
                let error = error.to_string();
                if self.last_error.as_ref() != Some(&error) {
                    eprintln!("warning: settings not reloaded: {error}; keeping current settings");
                    self.last_error = Some(error);
                }
                return Changes::default();
            }
        };
        self.last_error = None;
        let (live, restart) = self.changes(&next, retry_sound);
        match restart {
            Some(keys) if keys.is_empty() => eprintln!("settings restart no longer required"),
            Some(keys) => eprintln!("settings restart required: {}", keys.join(", ")),
            None => {}
        }
        live
    }

    fn changes(&mut self, next: &Settings, retry_sound: bool) -> (Changes, Option<Vec<&'static str>>) {
        let mut live = Changes::default();
        for (key, last) in &mut self.live {
            let value = key.value(next);
            if value != *last || (retry_sound && value == LiveValue::World(LiveChange::Sound(true))) {
                *last = value;
                match value {
                    LiveValue::Speed(milli) => live.speed = Some(milli),
                    LiveValue::World(change) => live.world.push(change),
                }
            }
        }
        let mut restart_changed = false;
        for state in &mut self.startup {
            let value = state.key.get(next);
            let pending = (value != state.active).then_some(value);
            restart_changed |= pending != state.pending;
            state.pending = pending;
        }
        let restart = restart_changed
            .then(|| self.startup.iter().filter(|state| state.pending.is_some()).map(|state| state.key.name).collect());
        (live, restart)
    }

    /// Adopt the keys the game itself just applied and wrote. Unrelated edits still go through reload.
    pub fn observe_write(&mut self, settings: &Settings, keys: &[(&str, &str)]) {
        let wrote = |name| keys.iter().any(|(key, _)| *key == name);
        for (key, last) in &mut self.live {
            let name = match *last {
                LiveValue::Speed(_) => "game.speed",
                LiveValue::World(change) => change.name(),
            };
            if wrote(name) {
                *last = key.value(settings);
            }
        }
        for state in &mut self.startup {
            if wrote(state.key.name) {
                state.active = state.key.get(settings);
                state.pending = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_testkit::Scratch;
    use std::fs;

    #[test]
    fn reload_keeps_precedence_and_survives_invalid_and_missing_files() {
        let dir = Scratch::new("config-reload");
        let path = dir.join("settings.toml");
        let overrides = Overrides { set: vec![("game.hirahira".into(), "on".into())], ..Overrides::default() };
        fs::write(&path, "").unwrap();
        let settings = Settings::load(Some(&path), Some(Mode::Wallpaper)).unwrap();
        let settings = settings.with_overrides(&overrides).unwrap();
        let mut reload = Reload::new(&settings, overrides, Mode::Wallpaper).unwrap();
        for (text, expected) in [
            (
                Some("[audio]\nvolume = 50\n[wallpaper.audio]\nvolume = 25\n[game]\nhirahira = false\n"),
                &[LiveChange::Volume(25)][..],
            ),
            (Some("[audio]\nvolume = 60\n[wallpaper.audio]\nvolume = 25\n"), &[][..]),
            (Some("[audio]\nvolume = "), &[][..]),
            (None, &[][..]),
            (Some("[wallpaper.audio]\nvolume = 25\n"), &[][..]),
            (Some("[game]\ncamera = 'manual'\n"), &[LiveChange::Camera(false), LiveChange::Volume(100)][..]),
        ] {
            if let Some(text) = text {
                fs::write(&path, text).unwrap();
            } else {
                fs::remove_file(&path).unwrap();
            }
            assert_eq!(reload.read(false).world, expected, "{text:?}");
        }
    }

    #[test]
    fn reload_reports_restart_until_reverted_and_keeps_other_edits_after_a_menu_write() {
        let mode = Mode::Window;
        let parse = |text| crate::parse(text, Path::new(""), Some(mode)).unwrap();
        let initial = Settings { source: Some(PathBuf::from("settings.toml")), ..parse("") };
        let mut reload = Reload::new(&initial, Overrides::default(), mode).unwrap();
        let next = parse("[graphics]\nbackend = 'opengl'\n[game]\ncamera = 'manual'\n[audio]\nvolume = 31\n");
        reload.observe_write(&next, &[("game.camera", "manual")]);
        assert_eq!(
            reload.changes(&next, false),
            (Changes { world: vec![LiveChange::Volume(31)], speed: None }, Some(vec!["graphics.backend"]))
        );
        assert_eq!(reload.changes(&next, false), (Changes::default(), None));
        let reverted = parse("[game]\ncamera = 'manual'\n[audio]\nvolume = 31\n");
        assert_eq!(reload.changes(&reverted, false), (Changes::default(), Some(vec![])));
    }

    #[test]
    fn the_next_save_retries_a_rejected_audio_enable() {
        let dir = Scratch::new("reload-sound-retry");
        let path = dir.join("settings.toml");
        fs::write(&path, "[audio]\nenabled = false").unwrap();
        let settings = Settings::load(Some(&path), Some(Mode::Window)).unwrap();
        let mut reload = Reload::new(&settings, Overrides::default(), Mode::Window).unwrap();
        fs::write(&path, "[audio]\nenabled = true").unwrap();
        assert_eq!(reload.read(false).world, [LiveChange::Sound(true)]);
        assert!(reload.read(false).world.is_empty());
        assert_eq!(reload.read(true).world, [LiveChange::Sound(true)]);
        fs::write(&path, "[audio]\nenabled = false").unwrap();
        assert_eq!(reload.read(true).world, [LiveChange::Sound(false)]);
        assert!(reload.read(true).world.is_empty());
    }
}
