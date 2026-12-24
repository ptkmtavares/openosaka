//! When the wallpaper may draw: the pause (`pause::Policy` over the observed conditions) and the frame cap
//! (`frame.max_fps`, lowered while power is saved). Decisions are reported as changes, which print as their log line;
//! `Presentation` applies them.
use std::{fmt, time::Duration};

use openosaka_config::Settings;
use openosaka_runtime::{
    pacer::interval,
    power::{Power, frame_cap},
};

use super::pause::{Conditions, PauseReason, Policy};

/// The wallpaper's frame cap: `frame.max_fps` (unset = the display rate), lowered to `frame.battery_fps` while power is
/// being saved (on battery or in the power-saving mode). A wallpaper whose pause for that condition is on does not
/// draw then, so the lowered rate is only ever seen with the pause turned off.
#[derive(Clone, Copy, Debug)]
struct FrameCap {
    user: Option<u32>,
    battery: u32,
}

impl FrameCap {
    fn from_settings(settings: &Settings) -> Self {
        Self { user: settings.frame.max_fps, battery: settings.frame.battery_fps }
    }

    /// Whether the cap ever differs from `frame.max_fps`, which is when the power state has to be read.
    fn adapts(self) -> bool {
        self.battery != 0
    }

    /// The time between two presents while `saving` power or not; `None` presents at the display rate.
    fn interval(self, saving: bool) -> Option<Duration> {
        interval(frame_cap(self.user, self.battery, saving).unwrap_or(0))
    }
}

/// A change of the pause to apply.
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

/// A change of the frame cap to apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CapChange {
    /// The new time between two presents; `None` presents at the display rate.
    pub interval: Option<Duration>,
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
    /// What is observed. A window system writes the fields it can detect; `update_pause` and `update_cap` read them.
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
    pub(crate) fn paused(&self) -> Option<PauseReason> {
        self.paused
    }

    /// The frame cap, as last applied.
    pub(crate) fn interval(&self) -> Option<Duration> {
        self.interval
    }

    /// Records what the conditions ask for and reports the change from what was applied. `software` says the GPU is a
    /// software adapter, which a pause never releases.
    pub(crate) fn update_pause(&mut self, warm: bool, software: bool) -> Option<PauseChange> {
        // Nothing pauses before `warm`: a wallpaper that starts on battery draws its first frame and pauses on it.
        let reason = self.policy.reason(&self.conditions).filter(|_| warm);
        if reason == self.paused {
            return None;
        }
        self.paused = reason;
        Some(match reason {
            Some(reason) => PauseChange::Paused { reason, release_gpu: reason.releases_gpu(software) },
            None => PauseChange::Resumed,
        })
    }

    /// Records the frame cap the power conditions ask for and reports the change from what was applied.
    pub(crate) fn update_cap(&mut self) -> Option<CapChange> {
        let interval = self.cap.interval(self.conditions.saving_power());
        if interval == self.interval {
            return None;
        }
        self.interval = interval;
        Some(CapChange { interval })
    }

    /// Whether the power state is read at all: when the policy or the frame cap depends on it.
    pub(crate) fn polls_power(&self) -> bool {
        self.policy.on_battery || self.policy.power_saver || self.cap.adapts()
    }

    /// Reads the power conditions the policy and the frame cap care about.
    pub(crate) fn poll_power(&mut self, power: &Power) {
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
    fn the_cap_follows_the_power_state() {
        let capped = settings(|s| {
            s.frame.max_fps = Some(60);
            s.frame.battery_fps = 30;
            s.wallpaper.pause_on_battery = false;
        });
        let mut throttle = Throttle::new(&capped);
        assert_eq!(throttle.update_cap(), None, "a new throttle starts at frame.max_fps");
        throttle.conditions.on_battery = true;
        let lowered = throttle.update_cap().expect("battery lowers the cap");
        assert!(lowered.interval > throttle.cap.interval(false), "the battery cap is slower");
        throttle.conditions.on_battery = false;
        assert_eq!(throttle.update_cap().map(|change| change.interval), Some(throttle.cap.interval(false)));
    }

    #[test]
    fn the_wallpaper_cap_is_frame_max_fps_lowered_to_the_battery_cap_only_while_saving() {
        let cap = |fps: u32, battery: u32| {
            FrameCap::from_settings(&settings(|s| {
                s.frame.max_fps = Some(fps).filter(|fps| *fps > 0);
                s.frame.battery_fps = battery;
            }))
        };
        let fps = |interval: Option<Duration>| interval.map(|interval| (1.0 / interval.as_secs_f64()).round() as u32);
        let shipped = cap(60, 30);
        assert!(shipped.adapts());
        assert_eq!((fps(shipped.interval(false)), fps(shipped.interval(true))), (Some(60), Some(30)));
        assert_eq!(fps(cap(0, 30).interval(false)), None, "the display rate on mains");
        assert_eq!(fps(cap(0, 30).interval(true)), Some(30), "capped on battery");
        assert_eq!(fps(cap(24, 30).interval(true)), Some(24), "a lower frame.max_fps stays");
        let off = cap(60, 0);
        assert!(!off.adapts());
        assert_eq!(fps(off.interval(true)), Some(60), "battery_fps 0 never lowers it");
    }

    #[test]
    fn a_new_throttle_starts_at_the_cap_the_pass_thread_starts_with() {
        for fps in [0, 24, 60] {
            let settings = settings(|s| s.frame.max_fps = Some(fps).filter(|fps| *fps > 0));
            assert_eq!(Throttle::new(&settings).interval(), interval(fps), "{fps}");
        }
    }
}
