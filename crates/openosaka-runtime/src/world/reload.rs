//! Orders file edits with speed controls and applies world settings between passes.

use std::sync::atomic::Ordering;

use openosaka_config::{
    MILLI, Pacing,
    reload::{LiveChange, Reload},
};

use super::{Autonomous, MenuCommand, Shared, WorldError};

impl<'s> Shared<'s> {
    /// Handles speed on the frontend, where the tray and keyboard also change it. Returns the applied speed and
    /// the remaining changes for the world owner. `pacing` is the running clock, not the file's next-launch value.
    pub fn read_settings(&self, reload: &mut Reload, pacing: Pacing) -> (Option<u32>, Vec<LiveChange>) {
        let changes = reload.read(self.retry_sound.load(Ordering::Acquire));
        let speed = changes.speed.filter(|&milli| {
            if pacing != Pacing::Modern {
                if milli != MILLI {
                    eprintln!("warning: setting game.speed not reloaded: requires game.pacing = \"modern\"");
                }
                return false;
            }
            let previous = self.speed_milli();
            if previous == milli {
                return false;
            }
            self.set_speed_milli(milli);
            let multiplier = |value| f64::from(value) / f64::from(MILLI);
            eprintln!("settings reloaded: game.speed {} -> {}", multiplier(previous), multiplier(milli));
            true
        });
        (speed, changes.world)
    }

    /// Applies live values to the running world. Returns only changes that took effect, for the menu.
    pub fn apply_settings(&self, world: &mut Autonomous<'s>, mut changes: Vec<LiveChange>) -> Vec<LiveChange> {
        let mut applied = Vec::new();
        changes.retain(|&change| {
            let result = apply_setting(world, change);
            #[cfg(feature = "audio")]
            if matches!(change, LiveChange::Sound(_)) {
                self.retry_sound.store(matches!(&result, Err(WorldError::Audio(_))), Ordering::Release);
            }
            match result {
                Ok(Some(previous)) => {
                    applied.push(format!("{} {previous} -> {change}", change.name()));
                    return true;
                }
                Ok(None) => {}
                Err(error) => eprintln!("warning: setting {} not reloaded: {error}", change.name()),
            }
            false
        });
        if !applied.is_empty() {
            eprintln!("settings reloaded: {}", applied.join(", "));
        }
        changes
    }
}

fn apply_setting(world: &mut Autonomous<'_>, change: LiveChange) -> Result<Option<LiveChange>, WorldError> {
    let (previous, command) = match change {
        LiveChange::Camera(on) => (LiveChange::Camera(world.scene.camera_auto()), MenuCommand::Camera(on)),
        LiveChange::Hirahira(on) => (LiveChange::Hirahira(world.sim.hirahira()), MenuCommand::Hirahira(on)),
        LiveChange::Sound(on) => (LiveChange::Sound(sound_enabled(world)), MenuCommand::Sound(on)),
        LiveChange::Volume(percent) => return set_volume(world, percent),
    };
    if previous == change {
        return Ok(None);
    }
    world.apply_menu(command)?;
    world.journal_menu(command);
    Ok(Some(previous))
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
fn set_volume(world: &mut Autonomous<'_>, percent: u8) -> Result<Option<LiveChange>, WorldError> {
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
    Ok((previous != percent).then_some(LiveChange::Volume(previous)))
}

#[cfg(not(feature = "audio"))]
fn set_volume(_: &mut Autonomous<'_>, _: u8) -> Result<Option<LiveChange>, WorldError> {
    Err(WorldError::NoAudioFeature)
}
