//! Orders file edits with speed controls and applies world settings between passes.

use std::sync::atomic::Ordering;

use openosaka_config::{
    DEFAULT_AUDIO, DEFAULT_CAMERA_AUTO, DEFAULT_HIRAHIRA, DEFAULT_WINDOW_CONFIG, Pacing, Settings,
    reload::{Change, Changes, Group, Reload, WorldSetting},
};

use super::session::Setting;
use super::{Autonomous, MenuCommand, Shared, WorldError};

/// World settings the file changed, with the settings they were read from. The pass thread applies them, and a
/// frontend gets back the ones that took effect to reflect them in its own controls.
#[derive(Debug)]
pub struct Applied {
    /// The file's settings with the command-line overrides on top.
    pub settings: Box<Settings>,
    /// The changes.
    pub changes: Vec<Change>,
}

/// An edit of the settings file, as far as the frontend's own thread is concerned.
#[derive(Debug)]
pub struct Reloaded {
    /// What changed. `frontend` keeps the groups that the frontend applies itself, minus the speed.
    pub changes: Changes,
    /// The new game speed in thousandths when the edit changed it and the speed took effect.
    pub speed: Option<u32>,
}

impl<'s> Shared<'s> {
    /// Reads the file for a frontend and orders the speed with the tray and the keyboard, which also change it.
    /// `pacing` is the running clock, not the file's next-launch value: a setting that only modern pacing honours
    /// is reported and left out under the original one.
    pub fn read_settings(&self, reload: &mut Reload, pacing: Pacing) -> Option<Reloaded> {
        let retry: &[WorldSetting] =
            if self.retry_sound.load(Ordering::Acquire) { &[WorldSetting::Sound] } else { &[] };
        let mut changes = reload.read(retry)?;
        if pacing != Pacing::Modern {
            changes.frontend.retain(|change| {
                let blocked = change.group().is_some_and(Group::modern_pacing_only);
                if blocked {
                    crate::warning!(
                        "config",
                        "setting {} not reloaded: requires game.pacing = \"modern\"",
                        change.name
                    );
                }
                !blocked
            });
        }
        let mut speed = None;
        let moved = changes.take(Group::Speed);
        if !moved.is_empty() {
            let milli = changes.settings.game.speed_milli;
            if self.speed_milli() != milli {
                self.set_speed_milli(milli);
                Change::announce(&moved);
                speed = Some(milli);
            }
        }
        (speed.is_some() || !changes.world.is_empty() || !changes.frontend.is_empty())
            .then_some(Reloaded { changes, speed })
    }

    /// Applies world settings between passes. Returns only the changes that took effect, for the frontend's controls.
    pub fn apply_settings(&self, world: &mut Autonomous<'s>, mut pending: Applied) -> Applied {
        pending.changes.retain(|change| {
            let Some(setting) = change.world() else { return false };
            let result = apply_setting(world, &pending.settings, setting);
            #[cfg(feature = "audio")]
            if setting == WorldSetting::Sound {
                self.retry_sound.store(matches!(&result, Err(WorldError::Audio(_))), Ordering::Release);
            }
            match result {
                Ok(applied) => applied,
                Err(error) => {
                    crate::warning!("config", "setting {} not reloaded: {error}", change.name);
                    false
                }
            }
        });
        let canvas_moved = pending
            .changes
            .iter()
            .any(|change| matches!(change.world(), Some(WorldSetting::Resolution | WorldSetting::Clip)));
        if canvas_moved && let Err(error) = self.reproject(world) {
            crate::warning!("config", "the canvas changed but the frame shown could not follow: {error}");
        }
        Change::announce(&pending.changes);
        pending
    }
}

/// Puts `setting` of `settings` in force in the world. `Ok(false)`: it already was, so there is nothing to report.
fn apply_setting(world: &mut Autonomous<'_>, settings: &Settings, setting: WorldSetting) -> Result<bool, WorldError> {
    match setting {
        WorldSetting::Camera => {
            let on = settings.game.camera_auto.unwrap_or(DEFAULT_CAMERA_AUTO);
            menu(world, on != world.scene.camera_auto(), MenuCommand::Camera(on))
        }
        WorldSetting::Hirahira => {
            let on = settings.game.hirahira.unwrap_or(DEFAULT_HIRAHIRA);
            menu(world, on != world.sim.hirahira(), MenuCommand::Hirahira(on))
        }
        WorldSetting::Sound => {
            let on = settings.audio.enabled.unwrap_or(DEFAULT_AUDIO);
            menu(world, on != sound_enabled(world), MenuCommand::Sound(on))
        }
        WorldSetting::Volume => set_volume(world, settings.audio.volume),
        WorldSetting::SmoothTransitions => {
            set_visual(world, Setting::SmoothTransitions(settings.visual.smooth_transitions))
        }
        WorldSetting::SmoothLighting => set_visual(world, Setting::SmoothLighting(settings.visual.smooth_lighting)),
        WorldSetting::SmoothCamera => set_visual(world, Setting::SmoothCamera(settings.visual.smooth_camera)),
        WorldSetting::SecondaryPhysics => {
            set_visual(world, Setting::SecondaryPhysics(settings.visual.secondary_physics))
        }
        WorldSetting::MuteWhenHidden => Ok(set_mute_when_hidden(world, settings.audio.mute_when_hidden)),
        WorldSetting::Device => set_device(world, settings.audio.device.as_deref()),
        WorldSetting::Resolution => {
            let config = settings.resolution.unwrap_or(DEFAULT_WINDOW_CONFIG);
            menu(world, i32::from(config) != world.overlays.window_config, MenuCommand::Resolution(config))
        }
        WorldSetting::Clip => {
            menu(world, settings.window.clip != world.overlays.clip, MenuCommand::Clip(settings.window.clip))
        }
    }
}

/// Applies and journals a menu row when `changes` the world, so a replay reaches the same state.
fn menu(world: &mut Autonomous<'_>, changes: bool, command: MenuCommand) -> Result<bool, WorldError> {
    if changes {
        world.apply_menu(command)?;
        world.journal_menu(command);
    }
    Ok(changes)
}

/// Applies a presentation option, which never changes the simulation. `Ok(false)`: it already was in force. Shared by
/// the file reload and the debug session's `SetOption`.
pub(super) fn set_visual(world: &mut Autonomous<'_>, setting: Setting) -> Result<bool, WorldError> {
    match setting {
        Setting::SmoothTransitions(on) => {
            if world.visual.smooth_transitions == on {
                return Ok(false);
            }
            if on {
                world.transition.request_reset();
            }
            world.visual.smooth_transitions = on;
        }
        Setting::SmoothLighting(on) => {
            if world.visual.smooth_lighting == on {
                return Ok(false);
            }
            world.visual.smooth_lighting = on;
        }
        Setting::SmoothCamera(on) => {
            if world.visual.smooth_camera == on {
                return Ok(false);
            }
            world.scene.set_smooth_camera(on);
            world.visual.smooth_camera = on;
        }
        Setting::SecondaryPhysics(on) => {
            if world.visual.secondary_physics == on {
                return Ok(false);
            }
            let lines = world.scene.set_secondary_physics(on).map_err(WorldError::Scene)?;
            super::build::report_skipped(&lines);
            world.skipped = lines;
            world.visual.secondary_physics = on;
        }
    }
    Ok(true)
}

#[cfg(feature = "audio")]
fn set_mute_when_hidden(world: &mut Autonomous<'_>, on: bool) -> bool {
    if world.audio.mute_when_hidden == on {
        return false;
    }
    world.audio.mute_when_hidden = on;
    if let Some(engine) = &world.audio.engine {
        engine.set_muted(on && world.audio.hidden.get(), std::time::Instant::now());
    }
    true
}

#[cfg(not(feature = "audio"))]
fn set_mute_when_hidden(_: &mut Autonomous<'_>, _: bool) -> bool {
    false
}

/// Plays through `device` from now on (`None` is the system's default). A sound that is off keeps the choice for when it
/// opens.
#[cfg(feature = "audio")]
fn set_device(world: &mut Autonomous<'_>, device: Option<&str>) -> Result<bool, WorldError> {
    if world.audio.device.as_deref() == device {
        return Ok(false);
    }
    if let Some(engine) = world.audio.engine.as_mut() {
        engine.set_device(device)?;
    }
    world.audio.device = device.map(str::to_owned);
    Ok(true)
}

#[cfg(not(feature = "audio"))]
fn set_device(_: &mut Autonomous<'_>, _: Option<&str>) -> Result<bool, WorldError> {
    Err(WorldError::NoAudioFeature)
}

#[cfg(feature = "audio")]
fn sound_enabled(world: &Autonomous<'_>) -> bool {
    world.audio.engine.as_ref().is_some_and(openosaka_audio::Audio::enabled)
}

#[cfg(not(feature = "audio"))]
fn sound_enabled(_: &Autonomous<'_>) -> bool {
    false
}

#[cfg(feature = "audio")]
fn set_volume(world: &mut Autonomous<'_>, percent: u8) -> Result<bool, WorldError> {
    let previous = if let Some(engine) = world.audio.engine.as_mut() {
        let previous = engine.volume_percent();
        if previous != percent {
            engine.set_volume_percent(percent);
        }
        previous
    } else if let Some(setup) = world.audio.deferred.as_mut() {
        std::mem::replace(&mut setup.volume, percent)
    } else {
        return Err(WorldError::NoAudioEngine);
    };
    Ok(previous != percent)
}

#[cfg(not(feature = "audio"))]
fn set_volume(_: &mut Autonomous<'_>, _: u8) -> Result<bool, WorldError> {
    Err(WorldError::NoAudioFeature)
}
