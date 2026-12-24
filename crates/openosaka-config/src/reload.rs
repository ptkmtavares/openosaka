//! Compare edits against the settings of a running frontend.
//!
//! A key is reloadable when the registry gives it a [`Live`]: who applies a new value. The reader here only diffs the
//! effective settings of the file against the last ones it saw; applying is up to the owner (the world on the pass
//! thread, or the frontend), which reads the new value from the [`Settings`] that come with the changes. A new live
//! key is one entry in its `keys/<section>.rs` and one arm in its owner.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use toml::Value;

use crate::keys::{Key, keys};
use crate::{Mode, Overrides, Settings};

/// A setting the running world applies on its own thread, one at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldSetting {
    /// `game.camera`.
    Camera,
    /// `game.hirahira`.
    Hirahira,
    /// `audio.enabled`.
    Sound,
    /// `audio.volume`.
    Volume,
    /// `modern.smooth_transitions`.
    SmoothTransitions,
    /// `modern.smooth_lighting`.
    SmoothLighting,
    /// `modern.smooth_camera`.
    SmoothCamera,
    /// `modern.secondary_physics`.
    SecondaryPhysics,
    /// `audio.mute_when_hidden`.
    MuteWhenHidden,
    /// `audio.device`.
    Device,
    /// `display.resolution`: the canvas follows in the frontend once the world accepted it.
    Resolution,
    /// `window.clip`: the window shape follows in the frontend once the world accepted it.
    Clip,
}

/// Settings a frontend applies together: it reads the whole group again from the new [`Settings`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// `game.speed`, ordered with the tray and the speed key by the runtime.
    Speed,
    /// `frame.max_fps`, `frame.battery_fps` and `modern.interpolation`: how often a frame is presented.
    Cadence,
    /// `[color]`, `graphics.render_scale`, `graphics.upscale_filter`, `graphics.sharpen`, `graphics.post_aa` and
    /// `frame.latency`: how the presenter draws the scene.
    Render,
    /// `frame.present_mode`.
    PresentMode,
    /// `display.fit`: where the scene sits in the surface.
    Layout,
    /// `[controls]` and `[drag]`: what the pointer and the keys do.
    Input,
    /// The `wallpaper.on_*` keys and `wallpaper.per_monitor`: what the wallpaper does under each condition.
    Policy,
    /// `window.fullscreen`, `window.fix_position` and `window.topmost`: how the window is placed. The wallpaper has
    /// no window and ignores them.
    Window,
    /// The `[interface]` keys and the menu's own keys (`controls.back_key`, `controls.peek_key`, `controls.search_key`):
    /// how the in-game menu looks and what it answers to. The wallpaper has no menu and ignores them.
    Menu,
}

impl Group {
    /// Whether the group only takes effect with `game.pacing = "modern"`: under the original pacing the frame rate
    /// is the game speed, so the speed and the frame caps are not free to change.
    pub const fn modern_pacing_only(self) -> bool {
        matches!(self, Self::Speed | Self::Cadence)
    }
}

/// Who applies a new value of a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Live {
    /// The world, between two passes.
    World(WorldSetting),
    /// The frontend, which re-reads its group.
    Frontend(Group),
}

impl Live {
    /// Whether the frontend of `mode` never reads the key although its scope says it may: the wallpaper has no
    /// window and its canvas is never clipped.
    pub const fn ignored_by(self, mode: Mode) -> bool {
        matches!(mode, Mode::Wallpaper)
            && matches!(self, Self::Frontend(Group::Window | Group::Menu) | Self::World(WorldSetting::Clip))
    }
}

/// One live key whose effective value changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// Who applies it.
    pub live: Live,
    /// The key, `section.key`.
    pub name: &'static str,
    from: Option<Value>,
    to: Option<Value>,
}

impl Change {
    /// The group a frontend applies it with; `None` for a change of the world.
    pub const fn group(&self) -> Option<Group> {
        match self.live {
            Live::Frontend(group) => Some(group),
            Live::World(_) => None,
        }
    }

    /// The world setting it changes; `None` for a change of a frontend.
    pub const fn world(&self) -> Option<WorldSetting> {
        match self.live {
            Live::World(setting) => Some(setting),
            Live::Frontend(_) => None,
        }
    }

    /// Replaces this change by a newer one of the same key that arrived before this one was applied: the value
    /// the key had before this change stays the `from`, so the announcement names the hop that really happened.
    pub fn supersede(&mut self, newer: Self) {
        debug_assert_eq!(self.name, newer.name, "only changes of one key supersede each other");
        self.to = newer.to;
    }

    /// Tells on stderr that `applied` took effect. Prints nothing for an empty list.
    pub fn announce(applied: &[Self]) {
        if !applied.is_empty() {
            let list: Vec<String> = applied.iter().map(ToString::to_string).collect();
            tracing::info!(target: "openosaka::config", event = "config.reloaded", detail = %format_args!("settings reloaded: {}", list.join(", ")));
        }
    }
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let show = |value: &Option<Value>| value.as_ref().map_or_else(|| "unset".to_owned(), ToString::to_string);
        write!(f, "{} {} -> {}", self.name, show(&self.from), show(&self.to))
    }
}

/// What an edit changed in the keys a running frontend can apply, with the settings it now has.
#[derive(Clone, Debug, PartialEq)]
pub struct Changes {
    /// The file's settings with the command-line overrides on top: where owners read the new values.
    pub settings: Settings,
    /// Changes for the world's thread.
    pub world: Vec<Change>,
    /// Changes for the frontend.
    pub frontend: Vec<Change>,
}

impl Changes {
    /// Whether the frontend has to apply a change of `group`.
    pub fn touches(&self, group: Group) -> bool {
        self.frontend.iter().any(|change| change.group() == Some(group))
    }

    /// Takes the changes of `group` out of the frontend's list.
    pub fn take(&mut self, group: Group) -> Vec<Change> {
        let (taken, kept) =
            std::mem::take(&mut self.frontend).into_iter().partition(|change| change.group() == Some(group));
        self.frontend = kept;
        taken
    }
}

struct LiveKey {
    key: &'static Key,
    live: Live,
    last: Option<Value>,
}

struct StartupKey {
    key: &'static Key,
    active: Option<Value>,
    pending: Option<Option<Value>>,
}

/// The value a key has in `settings`, its default when the file leaves it unset.
fn effective(key: &Key, settings: &Settings) -> Option<Value> {
    key.get(settings).or_else(|| key.default_value())
}

/// The last valid settings observed for a frontend, and the startup values still in effect.
pub struct Reload {
    path: PathBuf,
    overrides: Overrides,
    mode: Mode,
    live: Vec<LiveKey>,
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
            match key.live() {
                Some(kind) if kind.ignored_by(mode) => {}
                Some(kind) => live.push(LiveKey { key, live: kind, last: effective(key, settings) }),
                None => startup.push(StartupKey { key, active: key.get(settings), pending: None }),
            }
        }
        Some(Self { path, overrides, mode, live, startup, last_error: None })
    }

    /// The settings file to observe, including after an editor replaces it in place.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Validate an edit before changing anything. `retry` are world settings whose last application failed: they come
    /// back as changes even when the file did not change them. Reports invalid files and pending restarts on stderr.
    pub fn read(&mut self, retry: &[WorldSetting]) -> Option<Changes> {
        let next = Settings::load(Some(&self.path), Some(self.mode)).and_then(|settings| {
            settings.with_overrides(&self.overrides).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
        });
        let next = match next {
            Ok(next) => next,
            Err(error) => {
                let error = error.to_string();
                if self.last_error.as_ref() != Some(&error) {
                    tracing::warn!(target: "openosaka::config", event = "config.warning", detail = %format_args!("settings not reloaded: {error}; keeping current settings"));
                    self.last_error = Some(error);
                }
                return None;
            }
        };
        self.last_error = None;
        let (live, restart) = self.changes(next, retry);
        match restart {
            Some(keys) if keys.is_empty() => {
                tracing::info!(target: "openosaka::config", event = "config.restart", detail = %format_args!("settings restart no longer required"))
            }
            Some(keys) => {
                tracing::info!(target: "openosaka::config", event = "config.restart", detail = %format_args!("settings restart required: {}", keys.join(", ")))
            }
            None => {}
        }
        live
    }

    fn changes(&mut self, next: Settings, retry: &[WorldSetting]) -> (Option<Changes>, Option<Vec<&'static str>>) {
        let (mut world, mut frontend) = (Vec::new(), Vec::new());
        for tracked in &mut self.live {
            let value = effective(tracked.key, &next);
            let retried = matches!(tracked.live, Live::World(setting) if retry.contains(&setting));
            if value == tracked.last && !retried {
                continue;
            }
            let from = std::mem::replace(&mut tracked.last, value.clone());
            let change = Change { live: tracked.live, name: tracked.key.name, from, to: value };
            match tracked.live {
                Live::World(_) => world.push(change),
                Live::Frontend(_) => frontend.push(change),
            }
        }
        let mut restart_changed = false;
        for state in &mut self.startup {
            let value = state.key.get(&next);
            let pending = (value != state.active).then_some(value);
            restart_changed |= pending != state.pending;
            state.pending = pending;
        }
        let restart = restart_changed
            .then(|| self.startup.iter().filter(|state| state.pending.is_some()).map(|state| state.key.name).collect());
        let live = (!world.is_empty() || !frontend.is_empty()).then_some(Changes { settings: next, world, frontend });
        (live, restart)
    }

    /// Adopt the keys the game itself just applied and wrote. Unrelated edits still go through reload.
    pub fn observe_write(&mut self, settings: &Settings, keys: &[(&str, &str)]) {
        let wrote = |name| keys.iter().any(|(key, _)| *key == name);
        for tracked in &mut self.live {
            if wrote(tracked.key.name) {
                tracked.last = effective(tracked.key, settings);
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

    fn names(changes: Option<Changes>) -> Vec<&'static str> {
        changes.map_or_else(Vec::new, |changes| {
            changes.world.iter().chain(&changes.frontend).map(|change| change.name).collect()
        })
    }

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
                &["audio.volume"][..],
            ),
            (Some("[audio]\nvolume = 60\n[wallpaper.audio]\nvolume = 25\n"), &[][..]),
            (Some("[audio]\nvolume = "), &[][..]),
            (None, &[][..]),
            (Some("[wallpaper.audio]\nvolume = 25\n"), &[][..]),
            (Some("[game]\ncamera = 'manual'\n"), &["game.camera", "audio.volume"][..]),
        ] {
            if let Some(text) = text {
                fs::write(&path, text).unwrap();
            } else {
                fs::remove_file(&path).unwrap();
            }
            assert_eq!(names(reload.read(&[])), expected, "{text:?}");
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
        let (live, restart) = reload.changes(next.clone(), &[]);
        assert_eq!(names(live), ["audio.volume"]);
        assert_eq!(restart, Some(vec!["graphics.backend"]));
        let (live, restart) = reload.changes(next, &[]);
        assert_eq!((live, restart), (None, None));
        let reverted = parse("[game]\ncamera = 'manual'\n[audio]\nvolume = 31\n");
        assert_eq!(reload.changes(reverted, &[]), (None, Some(vec![])));
    }

    #[test]
    fn a_change_names_what_it_moved_and_who_applies_it() {
        let mode = Mode::Window;
        let parse = |text| crate::parse(text, Path::new(""), Some(mode)).unwrap();
        let initial = Settings { source: Some(PathBuf::from("settings.toml")), ..parse("") };
        let mut reload = Reload::new(&initial, Overrides::default(), mode).unwrap();
        let (live, _) = reload.changes(parse("[color]\nbrightness = 80\n[audio]\nvolume = 20\n"), &[]);
        let changes = live.unwrap();
        assert!(changes.touches(Group::Render));
        assert!(!changes.touches(Group::Input));
        assert_eq!(changes.world.iter().map(ToString::to_string).collect::<Vec<_>>(), ["audio.volume 50 -> 20"]);
        assert_eq!(
            changes.frontend.iter().map(ToString::to_string).collect::<Vec<_>>(),
            ["color.brightness 100 -> 80"]
        );
        assert_eq!(changes.settings.color.brightness_percent, 80);
    }

    #[test]
    fn a_newer_edit_before_the_first_is_applied_keeps_the_value_the_key_had() {
        let mode = Mode::Window;
        let parse = |text| crate::parse(text, Path::new(""), Some(mode)).unwrap();
        let initial = Settings { source: Some(PathBuf::from("settings.toml")), ..parse("") };
        let mut reload = Reload::new(&initial, Overrides::default(), mode).unwrap();
        let first = reload.changes(parse("[audio]\nvolume = 20\n"), &[]).0.unwrap();
        let second = reload.changes(parse("[audio]\nvolume = 35\n"), &[]).0.unwrap();
        let mut pending = first.world;
        for change in second.world {
            pending[0].supersede(change);
        }
        assert_eq!(pending.iter().map(ToString::to_string).collect::<Vec<_>>(), ["audio.volume 50 -> 35"]);
    }

    #[test]
    fn the_wallpaper_neither_applies_nor_asks_a_restart_for_keys_it_never_reads() {
        let parse = |text| crate::parse(text, Path::new(""), Some(Mode::Wallpaper)).unwrap();
        let initial = Settings { source: Some(PathBuf::from("settings.toml")), ..parse("") };
        let mut reload = Reload::new(&initial, Overrides::default(), Mode::Wallpaper).unwrap();
        let (live, restart) =
            reload.changes(parse("[window]\nclip = true\nfullscreen = 'borderless'\ntopmost = true\n"), &[]);
        assert_eq!((live, restart), (None, None));
    }

    #[test]
    fn the_next_save_retries_a_rejected_audio_enable() {
        let dir = Scratch::new("reload-sound-retry");
        let path = dir.join("settings.toml");
        fs::write(&path, "[audio]\nenabled = false").unwrap();
        let settings = Settings::load(Some(&path), Some(Mode::Window)).unwrap();
        let mut reload = Reload::new(&settings, Overrides::default(), Mode::Window).unwrap();
        fs::write(&path, "[audio]\nenabled = true").unwrap();
        assert_eq!(names(reload.read(&[])), ["audio.enabled"]);
        assert!(reload.read(&[]).is_none());
        assert_eq!(names(reload.read(&[WorldSetting::Sound])), ["audio.enabled"]);
        fs::write(&path, "[audio]\nenabled = false").unwrap();
        assert_eq!(names(reload.read(&[WorldSetting::Sound])), ["audio.enabled"]);
        assert!(reload.read(&[]).is_none());
    }
}
