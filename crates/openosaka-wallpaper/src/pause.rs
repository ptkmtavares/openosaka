//! The wallpaper's pause policy, shared by every frontend: the conditions an OS can detect, the settings that let a
//! condition through, and the one reason presentation is paused for. Presentation pauses and the simulation never does;
//! hidden batching, the background level, mute and the idle audio device follow from the pause through `Shared`.
//!
//! | Condition | Linux (Wayland) | Linux (X11) | Windows | Setting |
//! |---|---|---|---|---|
//! | session locked | covered by `Idle`: a client cannot observe another client's lock | not observed; a locked desktop is idle | `WTS_SESSION_LOCK`, shell state 1 | always |
//! | display off | not observed (a compositor that stops the frame callbacks of an output that is off idles it) | not observed | `GUID_SESSION_DISPLAY_STATUS` | always |
//! | idle | `ext-idle-notify-v1` | MIT-SCREEN-SAVER idle time | `GetLastInputInfo` | `wallpaper.idle_pause_s` (0 = never) |
//! | full-screen application | frame callbacks the compositor stops answering (`linux/cover.rs`: a covering window) | `VisibilityFullyObscured` | shell states 2 to 4, with the window in front covering the monitor | `wallpaper.pause_on_fullscreen` |
//! | on battery | `/sys/class/power_supply` | `/sys/class/power_supply` | `GUID_ACDC_POWER_SOURCE` | `wallpaper.pause_on_battery` |
//! | power saver | `/sys/firmware/acpi/platform_profile` | `/sys/firmware/acpi/platform_profile` | battery saver, energy saver | `wallpaper.pause_on_power_saver` |
//!
//! A covered output stops drawing while the others go on; the pause (the condition above) holds when every output is
//! covered. Each output presents once before a pause applies. A lock, blank display or covered output retains its
//! renderer; idle, battery and power-saver pauses release the GPU resources and rebuild on resume. Software
//! adapters retain their resources because dropping them does not reliably return the backing process memory.

use std::fmt;

use openosaka_config::Settings;

/// Why presentation is paused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PauseReason {
    SessionLocked,
    DisplayOff,
    Idle,
    Fullscreen,
    OnBattery,
    PowerSaver,
}

impl fmt::Display for PauseReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::SessionLocked => "the session is locked",
            Self::DisplayOff => "the display is off",
            Self::Idle => "the user is idle",
            Self::Fullscreen => "another window covers the output or runs full screen",
            Self::OnBattery => "the computer runs on battery",
            Self::PowerSaver => "the power-saving mode is on",
        })
    }
}

impl PauseReason {
    /// Whether this pause also drops the GPU context and the presenters (the surface keeps its last frame, the next
    /// present after the pause builds them again). The pauses that last (idleness, battery, the power-saving mode) do:
    /// the context holds its GPU memory the whole time and rebuilding it costs a fraction of a second once. The ones
    /// that come and go with what the user does (a full-screen application, a covering window, a lock, a display that
    /// turns off) keep it, so the wallpaper is back on the next frame. A software adapter (`software`: llvmpipe,
    /// lavapipe) never releases: its "GPU" memory is process memory that the allocator does not give back (measured:
    /// after the first release about 3 MiB of 190 MiB), so the release saves nothing and every resume pays a rebuild
    /// on the CPU.
    pub(crate) fn releases_gpu(self, software: bool) -> bool {
        !software && matches!(self, Self::Idle | Self::OnBattery | Self::PowerSaver)
    }
}

/// What a frontend currently observes. Each OS fills the fields it can detect and leaves the others `false`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Conditions {
    pub locked: bool,
    pub display_off: bool,
    pub idle: bool,
    pub fullscreen: bool,
    pub on_battery: bool,
    pub power_saver: bool,
}

impl Conditions {
    /// Whether power is being saved: on battery or in the power-saving mode. The frame cap of `frame.battery_fps`
    /// follows it.
    pub(crate) fn saving_power(&self) -> bool {
        self.on_battery || self.power_saver
    }
}

/// The conditions the settings let pause the wallpaper. A locked session, a display that is off and idleness have no
/// switch here: the first two are always on and idleness is `wallpaper.idle_pause_s`, which decides whether the frontend
/// ever reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Policy {
    pub fullscreen: bool,
    pub on_battery: bool,
    pub power_saver: bool,
}

impl Policy {
    pub(crate) fn from_settings(settings: &Settings) -> Self {
        Self {
            fullscreen: settings.wallpaper_pause_on_fullscreen,
            on_battery: settings.wallpaper_pause_on_battery,
            power_saver: settings.wallpaper_pause_on_power_saver,
        }
    }

    /// The reason presentation is paused, `None` when it runs. With several conditions true the first of this order is
    /// reported: it only names the pause in the log, every one of them pauses.
    pub(crate) fn reason(self, now: &Conditions) -> Option<PauseReason> {
        [
            (now.locked, PauseReason::SessionLocked),
            (now.display_off, PauseReason::DisplayOff),
            (now.idle, PauseReason::Idle),
            (now.fullscreen && self.fullscreen, PauseReason::Fullscreen),
            (now.on_battery && self.on_battery, PauseReason::OnBattery),
            (now.power_saver && self.power_saver, PauseReason::PowerSaver),
        ]
        .into_iter()
        .find_map(|(holds, reason)| holds.then_some(reason))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Policy = Policy { fullscreen: true, on_battery: true, power_saver: true };
    const NONE: Policy = Policy { fullscreen: false, on_battery: false, power_saver: false };

    fn only(set: impl FnOnce(&mut Conditions)) -> Conditions {
        let mut conditions = Conditions::default();
        set(&mut conditions);
        conditions
    }

    /// Every condition against every policy: the three that have a switch pause only while it is on, the other three
    /// pause always, and nothing observed means no pause. Every frontend builds its `Conditions` and asks this.
    #[test]
    fn each_condition_pauses_unless_its_setting_lets_it_through() {
        let table: [(Conditions, PauseReason, bool); 6] = [
            (only(|c| c.locked = true), PauseReason::SessionLocked, false),
            (only(|c| c.display_off = true), PauseReason::DisplayOff, false),
            (only(|c| c.idle = true), PauseReason::Idle, false),
            (only(|c| c.fullscreen = true), PauseReason::Fullscreen, true),
            (only(|c| c.on_battery = true), PauseReason::OnBattery, true),
            (only(|c| c.power_saver = true), PauseReason::PowerSaver, true),
        ];
        assert_eq!(ALL.reason(&Conditions::default()), None);
        assert_eq!(NONE.reason(&Conditions::default()), None);
        for (conditions, reason, switchable) in table {
            assert_eq!(ALL.reason(&conditions), Some(reason), "{reason:?} with every switch on");
            let expected = (!switchable).then_some(reason);
            assert_eq!(NONE.reason(&conditions), expected, "{reason:?} with every switch off");
        }
    }

    /// The release table: the pauses that last drop the GPU on a hardware adapter, none does on a software one, and
    /// the pauses that come and go never do.
    #[test]
    fn a_pause_releases_the_gpu_only_on_a_hardware_adapter_and_only_when_it_lasts() {
        let table = [
            (PauseReason::SessionLocked, false),
            (PauseReason::DisplayOff, false),
            (PauseReason::Idle, true),
            (PauseReason::Fullscreen, false),
            (PauseReason::OnBattery, true),
            (PauseReason::PowerSaver, true),
        ];
        for (reason, lasts) in table {
            assert_eq!(reason.releases_gpu(false), lasts, "{reason:?} on a hardware adapter");
            assert!(!reason.releases_gpu(true), "{reason:?} on a software adapter keeps the context");
        }
    }

    #[test]
    fn a_switch_opens_only_its_own_condition() {
        let everything = Conditions { fullscreen: true, on_battery: true, power_saver: true, ..Conditions::default() };
        assert_eq!(Policy { fullscreen: true, ..NONE }.reason(&everything), Some(PauseReason::Fullscreen));
        assert_eq!(Policy { on_battery: true, ..NONE }.reason(&everything), Some(PauseReason::OnBattery));
        assert_eq!(Policy { power_saver: true, ..NONE }.reason(&everything), Some(PauseReason::PowerSaver));
        assert_eq!(NONE.reason(&everything), None);
    }

    #[test]
    fn the_always_on_conditions_come_first_in_the_reason() {
        let all = Conditions {
            locked: true,
            display_off: true,
            idle: true,
            fullscreen: true,
            on_battery: true,
            power_saver: true,
        };
        assert_eq!(ALL.reason(&all), Some(PauseReason::SessionLocked));
        assert_eq!(ALL.reason(&Conditions { locked: false, ..all }), Some(PauseReason::DisplayOff));
        assert_eq!(ALL.reason(&Conditions { locked: false, display_off: false, ..all }), Some(PauseReason::Idle));
    }

    #[test]
    fn each_setting_switches_its_own_condition() {
        let mut settings = Settings::default();
        assert_eq!(Policy::from_settings(&settings), ALL);
        settings.wallpaper_pause_on_battery = false;
        assert_eq!(Policy::from_settings(&settings), Policy { on_battery: false, ..ALL });
        settings.wallpaper_pause_on_power_saver = false;
        assert_eq!(Policy::from_settings(&settings), Policy { on_battery: false, power_saver: false, ..ALL });
        settings.wallpaper_pause_on_fullscreen = false;
        assert_eq!(Policy::from_settings(&settings), NONE);
    }

    /// Power conditions either pause the wallpaper (their pause is on) or, with it turned off, lower its frame rate to
    /// `frame.battery_fps`; they never leave it drawing at the full rate, and mains never lowers it.
    #[test]
    fn a_power_condition_pauses_or_caps_the_wallpaper_and_mains_does_neither() {
        let cap = crate::common::FrameCap::from_settings(&Settings::default());
        let fps = |saving: bool| cap.interval(saving).map(|interval| (1.0 / interval.as_secs_f64()).round() as u32);
        let mains = Conditions::default();
        assert_eq!((ALL.reason(&mains), fps(mains.saving_power())), (None, Some(60)));
        for (condition, switch) in [
            (only(|c| c.on_battery = true), Policy { on_battery: false, ..ALL }),
            (only(|c| c.power_saver = true), Policy { power_saver: false, ..ALL }),
        ] {
            assert!(condition.saving_power());
            assert!(ALL.reason(&condition).is_some(), "with its pause on it is paused, whatever the cap");
            assert_eq!(switch.reason(&condition), None, "with its pause off it draws");
            assert_eq!(fps(condition.saving_power()), Some(30), "and at the battery cap");
        }
        assert!(!only(|c| c.fullscreen = true).saving_power() && !only(|c| c.idle = true).saving_power());
    }
}
