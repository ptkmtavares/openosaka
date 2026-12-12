//! What every frontend decides about when the wallpaper may draw: the pause (`pause::Policy` over the conditions the
//! frontend observes) and the frame cap (`frame.max_fps`, lowered while power is saved). The decisions are made here and
//! reported as changes, which print as the log line of the change; applying them (telling the pass thread, setting the
//! pacers, dropping the GPU) is the frontend's: `presentation` does it for the winit frontends, `linux::wall` for
//! Wayland, which has its own loop.
use std::{fmt, time::Duration};

use openosaka_config::Settings;

use crate::pause::{Conditions, PauseReason, Policy};
use crate::run::FrameCap;

/// A change of the pause that the frontend applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PauseChange {
    /// Presentation stops for `reason`; `release_gpu` says the presenters and the GPU context go too.
    Paused { reason: PauseReason, release_gpu: bool },
    /// Presentation runs again.
    Resumed,
}

impl fmt::Display for PauseChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Paused { reason, .. } => write!(f, "presentation paused: {reason} (simulation keeps running)"),
            Self::Resumed => f.write_str("presentation resumed"),
        }
    }
}

/// A change of the frame cap that the frontend applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CapChange {
    /// The new time between two presents; `None` presents at the display rate.
    pub interval: Option<Duration>,
    /// The cap was lifted while presentation runs: the pass thread must be asked for a frame at every pass again.
    pub lifted: bool,
}

impl fmt::Display for CapChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.interval {
            Some(interval) => write!(f, "frame cap: {:.0} fps", 1.0 / interval.as_secs_f64()),
            None => f.write_str("frame cap: the display rate"),
        }
    }
}

/// The pause and the frame cap of one running wallpaper.
pub(crate) struct Throttle {
    /// What the frontend observes. It writes the fields it can detect; `update_pause` and `update_cap` read them.
    pub(crate) conditions: Conditions,
    policy: Policy,
    cap: FrameCap,
    /// The reason presentation is paused for, as last applied.
    paused: Option<PauseReason>,
    /// The frame cap, as last applied.
    interval: Option<Duration>,
}

impl Throttle {
    pub(crate) fn new(settings: &Settings) -> Self {
        let cap = FrameCap::from_settings(settings);
        Self {
            conditions: Conditions::default(),
            policy: Policy::from_settings(settings),
            cap,
            paused: None,
            interval: cap.interval(false),
        }
    }

    /// Updates the configured frame cap; `update_cap` applies it against the observed power state.
    pub(crate) fn set_cap(&mut self, settings: &Settings) {
        self.cap = FrameCap::from_settings(settings);
    }

    /// Updates pause switches without discarding observed conditions or the applied pause.
    pub(crate) fn set_policy(&mut self, settings: &Settings) {
        self.policy = Policy::from_settings(settings);
    }

    /// Whether the settings let a covered output pause the wallpaper (`wallpaper.pause_on_fullscreen`).
    pub(crate) fn pauses_when_covered(&self) -> bool {
        self.policy.fullscreen
    }

    /// The reason presentation is paused for, as last applied.
    #[cfg(target_os = "linux")]
    pub(crate) fn paused(&self) -> Option<PauseReason> {
        self.paused
    }

    /// The frame cap, as last applied.
    pub(crate) fn interval(&self) -> Option<Duration> {
        self.interval
    }

    /// The reason the conditions ask presentation to pause for right now. Nothing pauses before `warm`: a wallpaper that
    /// starts on battery draws its first frame and then pauses on it, instead of pausing before it showed anything.
    pub(crate) fn reason(&self, warm: bool) -> Option<PauseReason> {
        self.policy.reason(&self.conditions).filter(|_| warm)
    }

    /// Records what the conditions ask for and reports the change from what was applied. `software` says the GPU is a
    /// software adapter, which a pause never releases.
    pub(crate) fn update_pause(&mut self, warm: bool, software: bool) -> Option<PauseChange> {
        let reason = self.reason(warm);
        if reason == self.paused {
            return None;
        }
        self.paused = reason;
        Some(match reason {
            Some(reason) => PauseChange::Paused { reason, release_gpu: reason.releases_gpu(software) },
            None => PauseChange::Resumed,
        })
    }

    /// Records the frame cap the power conditions ask for and reports the change from what was applied. Run it after
    /// `update_pause`: lifting the cap asks the pass thread for a frame only while presentation is not paused.
    pub(crate) fn update_cap(&mut self) -> Option<CapChange> {
        let interval = self.cap.interval(self.conditions.saving_power());
        if interval == self.interval {
            return None;
        }
        self.interval = interval;
        Some(CapChange { interval, lifted: interval.is_none() && self.paused.is_none() })
    }

    /// Whether the power state is read at all: when the policy or the frame cap depends on it.
    #[cfg(target_os = "linux")]
    pub(crate) fn polls_power(&self) -> bool {
        self.policy.on_battery || self.policy.power_saver || self.cap.adapts()
    }

    /// Reads the power conditions the policy and the frame cap care about.
    #[cfg(target_os = "linux")]
    pub(crate) fn poll_power(&mut self, power: &openosaka_runtime::power::Power) {
        if self.policy.on_battery || self.cap.adapts() {
            self.conditions.on_battery = power.on_battery();
        }
        if self.policy.power_saver || self.cap.adapts() {
            self.conditions.power_saver = power.power_saver();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(edit: impl FnOnce(&mut Settings)) -> Settings {
        let mut settings = Settings::default();
        edit(&mut settings);
        settings
    }

    #[test]
    fn a_pause_is_reported_once_per_change_and_never_before_the_first_frame() {
        let mut throttle = Throttle::new(&Settings::default());
        throttle.conditions.on_battery = true;
        assert_eq!(throttle.update_pause(false, false), None, "nothing pauses before a frame is on screen");
        let paused = PauseChange::Paused { reason: PauseReason::OnBattery, release_gpu: true };
        assert_eq!(throttle.update_pause(true, false), Some(paused));
        assert_eq!(throttle.paused, Some(PauseReason::OnBattery));
        assert_eq!(throttle.update_pause(true, false), None, "a pause already applied is not reported again");
        throttle.conditions.on_battery = false;
        assert_eq!(throttle.update_pause(true, false), Some(PauseChange::Resumed));
        assert_eq!(throttle.paused, None);
    }

    #[test]
    fn disabling_a_pause_policy_resumes_while_the_condition_remains() {
        let mut settings = Settings::default();
        settings.wallpaper.pause_on_battery = true;
        let mut throttle = Throttle::new(&settings);
        throttle.conditions.on_battery = true;
        assert!(matches!(throttle.update_pause(true, false), Some(PauseChange::Paused { .. })));
        settings.wallpaper.pause_on_battery = false;
        throttle.set_policy(&settings);
        assert_eq!(throttle.update_pause(true, false), Some(PauseChange::Resumed));
    }

    #[test]
    fn a_pause_that_lasts_keeps_a_software_adapter_and_one_that_comes_and_goes_keeps_every_gpu() {
        for (condition, software, release_gpu) in [
            (PauseReason::Idle, false, true),
            (PauseReason::Idle, true, false),
            (PauseReason::Fullscreen, false, false),
        ] {
            let mut throttle = Throttle::new(&Settings::default());
            match condition {
                PauseReason::Idle => throttle.conditions.idle = true,
                _ => throttle.conditions.fullscreen = true,
            }
            let change = throttle.update_pause(true, software);
            assert_eq!(
                change,
                Some(PauseChange::Paused { reason: condition, release_gpu }),
                "{condition:?} {software}"
            );
        }
    }

    #[test]
    fn the_cap_follows_the_power_state_and_reports_when_it_is_lifted_while_running() {
        let capped = settings(|s| {
            s.frame.max_fps = Some(60);
            s.frame.battery_fps = 30;
            s.wallpaper.pause_on_battery = false;
        });
        let mut throttle = Throttle::new(&capped);
        assert_eq!(throttle.update_cap(), None, "a new throttle starts at frame.max_fps");
        throttle.conditions.on_battery = true;
        let lowered = throttle.update_cap().expect("battery lowers the cap");
        assert_eq!((lowered.interval.is_some(), lowered.lifted), (true, false));
        assert!(lowered.interval > throttle.cap.interval(false), "the battery cap is slower");
        throttle.conditions.on_battery = false;
        assert_eq!(throttle.update_cap().map(|change| change.interval), Some(throttle.cap.interval(false)));

        let uncapped = settings(|s| {
            s.frame.max_fps = None;
            s.frame.battery_fps = 30;
            s.wallpaper.pause_on_battery = false;
        });
        let mut throttle = Throttle::new(&uncapped);
        throttle.conditions.on_battery = true;
        assert_eq!(throttle.update_cap().map(|change| change.lifted), Some(false));
        throttle.conditions.on_battery = false;
        assert_eq!(throttle.update_cap().map(|change| change.lifted), Some(true), "lifted while running");
    }

    #[test]
    fn the_cap_is_not_reported_lifted_while_presentation_is_paused() {
        let mut throttle = Throttle::new(&settings(|s| {
            s.frame.max_fps = None;
            s.frame.battery_fps = 30;
            s.wallpaper.pause_on_battery = false;
        }));
        throttle.conditions.on_battery = true;
        throttle.update_cap();
        throttle.conditions.on_battery = false;
        throttle.conditions.idle = true;
        throttle.update_pause(true, false);
        assert_eq!(throttle.update_cap().map(|change| change.lifted), Some(false), "paused, so nothing to ask for");
    }

    #[test]
    fn a_new_throttle_starts_at_the_cap_the_pass_thread_starts_with() {
        for fps in [0, 24, 60] {
            let settings = settings(|s| s.frame.max_fps = Some(fps).filter(|fps| *fps > 0));
            assert_eq!(Throttle::new(&settings).interval(), openosaka_runtime::pacer::interval(fps), "{fps}");
        }
    }
}
