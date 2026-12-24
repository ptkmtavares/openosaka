//! What the wallpaper does under each condition, shared by every window system: the conditions an OS can detect, the
//! `wallpaper.on_*` actions of the settings, and what they ask of one output's picture and of the sound. The simulation
//! never pauses; hidden batching, the background level and the idle audio device follow through `Shared`.
//!
//! | Condition | Linux (Wayland) | Linux (X11) | Windows | Setting |
//! |---|---|---|---|---|
//! | tray pause | tray | tray | tray | |
//! | session locked | covered by `Idle`: a client cannot observe another client's lock | not observed; a locked desktop is idle | `WTS_SESSION_LOCK`, shell state 1 | always |
//! | display off | not observed (a compositor that stops the frame callbacks of an output that is off idles it) | not observed | `GUID_SESSION_DISPLAY_STATUS` | always |
//! | idle | `ext-idle-notify-v1` | MIT-SCREEN-SAVER idle time | `GetLastInputInfo` | `wallpaper.idle_pause_s` (0 = never) |
//! | focused window | `wlr-foreign-toplevel-management` | `_NET_ACTIVE_WINDOW` | `GetForegroundWindow` | `wallpaper.on_focused` |
//! | maximized window | `wlr-foreign-toplevel-management` | `_NET_WM_STATE` | `IsZoomed` | `wallpaper.on_maximized` |
//! | full screen or covering window | `wlr-foreign-toplevel-management`, and frame callbacks the compositor stops answering (`backend/wayland/cover.rs`) | `_NET_WM_STATE`, `VisibilityFullyObscured` | shell states 2 to 4, with the window in front covering the monitor | `wallpaper.on_fullscreen` |
//! | another application plays sound | PulseAudio playback streams | PulseAudio playback streams | audio sessions of the render devices | `wallpaper.on_audio` |
//! | on battery | `/sys/class/power_supply` | `/sys/class/power_supply` | `GUID_ACDC_POWER_SOURCE` | `wallpaper.on_battery` |
//! | power saver | `/sys/firmware/acpi/platform_profile` | `/sys/firmware/acpi/platform_profile` | battery saver, energy saver | `wallpaper.on_power_saver` |
//!
//! With several conditions true the strongest action decides the picture, and any of them may ask for silence. Window
//! conditions belong to the output they happen on (`wallpaper.per_monitor`). Each output presents once before a pause
//! applies. A paused output keeps its renderer; a stopped one releases it. The GPU context goes when every output
//! stopped, except on a software adapter, whose memory the allocator may keep anyway.

use std::fmt;

use openosaka_config::{ConditionAction, Settings};

/// What happens to the picture of one output, from the mildest to the strongest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Picture {
    /// It is drawn.
    #[default]
    Run,
    /// The last frame stays and the renderer stays loaded.
    Pause,
    /// The last frame stays and the renderer is released.
    Stop,
}

/// Why a picture is frozen or the sound is off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PauseReason {
    Tray,
    SessionLocked,
    DisplayOff,
    Idle,
    Fullscreen,
    Maximized,
    Focused,
    OtherAudio,
    OnBattery,
    PowerSaver,
}

impl fmt::Display for PauseReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Tray => "paused from the tray",
            Self::SessionLocked => "the session is locked",
            Self::DisplayOff => "the display is off",
            Self::Idle => "the user is idle",
            Self::Fullscreen => "another window covers the output or runs full screen",
            Self::Maximized => "a window is maximized",
            Self::Focused => "another window is focused",
            Self::OtherAudio => "another application is playing sound",
            Self::OnBattery => "the computer runs on battery",
            Self::PowerSaver => "the power-saving mode is on",
        })
    }
}

/// What one condition, or several together, ask of an output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Effect {
    pub picture: Picture,
    /// Why the picture is not drawn: the first condition that asks for the strongest action.
    pub reason: Option<PauseReason>,
    /// The first condition that asks for silence; `None` leaves the sound alone.
    pub mute: Option<PauseReason>,
}

impl Effect {
    /// What `action` asks while the condition of `reason` holds; nothing while it does not.
    fn of(action: ConditionAction, holds: bool, reason: PauseReason) -> Self {
        if !holds {
            return Self::default();
        }
        match action {
            ConditionAction::Keep => Self::default(),
            ConditionAction::Mute => Self { mute: Some(reason), ..Self::default() },
            ConditionAction::Pause => Self { picture: Picture::Pause, reason: Some(reason), mute: None },
            ConditionAction::Stop => Self { picture: Picture::Stop, reason: Some(reason), mute: None },
        }
    }

    /// Both at once: the stronger picture action, silence if either asks for it.
    pub(crate) fn and(self, other: Self) -> Self {
        let stronger = if other.picture > self.picture { other } else { self };
        Self { picture: stronger.picture, reason: stronger.reason, mute: self.mute.or(other.mute) }
    }
}

/// The conditions a window system observes for the whole session. One it cannot detect stays `false`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Conditions {
    pub locked: bool,
    pub display_off: bool,
    pub idle: bool,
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

/// What other applications' windows do on one output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Windows {
    pub focused: bool,
    pub maximized: bool,
    pub fullscreen: bool,
}

impl Windows {
    /// The windows of both.
    pub(crate) fn merge(self, other: Self) -> Self {
        Self {
            focused: self.focused || other.focused,
            maximized: self.maximized || other.maximized,
            fullscreen: self.fullscreen || other.fullscreen,
        }
    }
}

/// The actions of the settings. A locked session, a display that is off, idleness and the tray pause have none: they
/// always freeze the picture, and idleness is timed by `wallpaper.idle_pause_s`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Policy {
    pub focused: ConditionAction,
    pub maximized: ConditionAction,
    pub fullscreen: ConditionAction,
    pub audio: ConditionAction,
    pub battery: ConditionAction,
    pub power_saver: ConditionAction,
    pub per_monitor: bool,
}

impl Policy {
    pub(crate) fn from_settings(settings: &Settings) -> Self {
        let wallpaper = &settings.wallpaper;
        Self {
            focused: wallpaper.on_focused,
            maximized: wallpaper.on_maximized,
            fullscreen: wallpaper.on_fullscreen,
            audio: wallpaper.on_audio,
            battery: wallpaper.on_battery,
            power_saver: wallpaper.on_power_saver,
            per_monitor: wallpaper.per_monitor,
        }
    }

    /// What the conditions of the whole session ask. The tray pause freezes and mutes above every setting.
    pub(crate) fn session(self, now: &Conditions, other_audio: bool, tray: bool) -> Effect {
        let tray = if tray {
            Effect { picture: Picture::Pause, reason: Some(PauseReason::Tray), mute: Some(PauseReason::Tray) }
        } else {
            Effect::default()
        };
        [
            (ConditionAction::Pause, now.locked, PauseReason::SessionLocked),
            (ConditionAction::Pause, now.display_off, PauseReason::DisplayOff),
            (ConditionAction::Stop, now.idle, PauseReason::Idle),
            (self.battery, now.on_battery, PauseReason::OnBattery),
            (self.power_saver, now.power_saver, PauseReason::PowerSaver),
        ]
        .into_iter()
        .map(|(action, holds, reason)| Effect::of(action, holds, reason))
        .fold(tray.and(self.over_other_audio(other_audio)), Effect::and)
    }

    /// What another application's sound asks. Every action but `keep` silences: a wallpaper that pauses or stops for
    /// that sound must not go on playing over it, whatever `audio.mute_when_hidden` says.
    fn over_other_audio(self, playing: bool) -> Effect {
        let effect = Effect::of(self.audio, playing, PauseReason::OtherAudio);
        let mute = effect.mute.or(effect.picture.ne(&Picture::Run).then_some(PauseReason::OtherAudio));
        Effect { mute, ..effect }
    }

    /// What the windows ask of the output they are on.
    pub(crate) fn windows(self, on: Windows) -> Effect {
        [
            (self.fullscreen, on.fullscreen, PauseReason::Fullscreen),
            (self.maximized, on.maximized, PauseReason::Maximized),
            (self.focused, on.focused, PauseReason::Focused),
        ]
        .into_iter()
        .map(|(action, holds, reason)| Effect::of(action, holds, reason))
        .fold(Effect::default(), Effect::and)
    }

    /// What is asked of one output: the `session` effect, and the windows on it (`own`) or, without
    /// `wallpaper.per_monitor`, on any output (`all`). Silence asked by a window anywhere is for the whole wallpaper.
    pub(crate) fn output(self, session: Effect, own: Windows, all: Windows) -> Effect {
        let windows = self.windows(if self.per_monitor { own } else { all });
        let mute = session.mute.or(self.windows(all).mute);
        Effect { mute, ..session.and(windows) }
    }

    /// Whether any window condition does anything, so that a window system has windows to observe.
    #[cfg(target_os = "linux")]
    pub(crate) fn needs_windows(self) -> bool {
        [self.focused, self.maximized, self.fullscreen].iter().any(|&action| action != ConditionAction::Keep)
    }

    /// Whether focus or maximization does anything: what only a list of windows tells.
    pub(crate) fn needs_window_list(self) -> bool {
        self.focused != ConditionAction::Keep || self.maximized != ConditionAction::Keep
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ConditionAction::{Keep, Mute, Pause, Stop};

    const KEEP: Policy = Policy {
        focused: Keep,
        maximized: Keep,
        fullscreen: Keep,
        audio: Keep,
        battery: Keep,
        power_saver: Keep,
        per_monitor: true,
    };

    fn only(set: impl FnOnce(&mut Conditions)) -> Conditions {
        let mut conditions = Conditions::default();
        set(&mut conditions);
        conditions
    }

    fn frozen(picture: Picture, reason: PauseReason) -> Effect {
        Effect { picture, reason: Some(reason), mute: None }
    }

    /// Lock, blank display and idleness act whatever the settings say; idleness also releases the renderer.
    #[test]
    fn the_conditions_without_a_setting_always_freeze_the_picture() {
        for (conditions, expected) in [
            (only(|c| c.locked = true), frozen(Picture::Pause, PauseReason::SessionLocked)),
            (only(|c| c.display_off = true), frozen(Picture::Pause, PauseReason::DisplayOff)),
            (only(|c| c.idle = true), frozen(Picture::Stop, PauseReason::Idle)),
        ] {
            assert_eq!(KEEP.session(&conditions, false, false), expected, "{conditions:?}");
        }
        assert_eq!(KEEP.session(&Conditions::default(), false, false), Effect::default());
    }

    #[test]
    fn each_action_freezes_or_silences_as_it_says() {
        for (action, picture, mute) in [
            (Keep, Picture::Run, false),
            (Mute, Picture::Run, true),
            (Pause, Picture::Pause, false),
            (Stop, Picture::Stop, false),
        ] {
            let policy = Policy { battery: action, audio: action, maximized: action, ..KEEP };
            let battery = policy.session(&only(|c| c.on_battery = true), false, false);
            let audio = policy.session(&Conditions::default(), true, false);
            assert_eq!(audio.mute, (action != Keep).then_some(PauseReason::OtherAudio), "{action:?} over sound");
            assert_eq!(audio.picture, picture, "{action:?} over sound");
            let window = policy.windows(Windows { maximized: true, ..Windows::default() });
            for (effect, reason) in [(battery, PauseReason::OnBattery), (window, PauseReason::Maximized)] {
                assert_eq!(effect.picture, picture, "{action:?} {reason:?}");
                assert_eq!(effect.mute, mute.then_some(reason), "{action:?} {reason:?}");
            }
        }
    }

    #[test]
    fn the_strongest_action_decides_the_picture_and_silence_adds_up() {
        let policy = Policy { audio: Mute, maximized: Pause, focused: Stop, ..KEEP };
        let session = policy.session(&Conditions::default(), true, false);
        let both = Windows { focused: true, maximized: true, fullscreen: false };
        let effect = policy.output(session, both, both);
        assert_eq!(
            effect,
            Effect { picture: Picture::Stop, reason: Some(PauseReason::Focused), mute: Some(PauseReason::OtherAudio) }
        );
    }

    #[test]
    fn the_tray_pause_freezes_and_silences_above_every_setting_but_a_stop() {
        let paused = KEEP.session(&Conditions::default(), false, true);
        assert_eq!(
            paused,
            Effect { picture: Picture::Pause, reason: Some(PauseReason::Tray), mute: Some(PauseReason::Tray) }
        );
        let idle = KEEP.session(&only(|c| c.idle = true), false, true);
        assert_eq!((idle.picture, idle.reason), (Picture::Stop, Some(PauseReason::Idle)));
        assert_eq!(idle.mute, Some(PauseReason::Tray));
    }

    #[test]
    fn a_window_condition_stays_on_its_output_unless_per_monitor_is_off() {
        let policy = Policy { maximized: Pause, focused: Mute, ..KEEP };
        let here = Windows { maximized: true, focused: true, fullscreen: false };
        let all = here.merge(Windows::default());
        let session = Effect::default();
        let other = policy.output(session, Windows::default(), all);
        assert_eq!(other.picture, Picture::Run, "the other output keeps drawing");
        assert_eq!(other.mute, Some(PauseReason::Focused), "sound is one for every output");
        assert_eq!(policy.output(session, here, all).picture, Picture::Pause);
        let shared = Policy { per_monitor: false, ..policy };
        assert_eq!(shared.output(session, Windows::default(), all).picture, Picture::Pause);
    }

    #[test]
    fn a_window_list_is_only_needed_for_focus_and_maximization() {
        assert!(!KEEP.needs_window_list());
        assert!(!Policy { fullscreen: Pause, ..KEEP }.needs_window_list());
        for policy in [Policy { focused: Mute, ..KEEP }, Policy { maximized: Stop, ..KEEP }] {
            assert!(policy.needs_window_list(), "{policy:?}");
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn windows_are_observed_while_a_window_condition_acts() {
        assert!(!KEEP.needs_windows());
        for policy in
            [Policy { fullscreen: Pause, ..KEEP }, Policy { focused: Mute, ..KEEP }, Policy { maximized: Stop, ..KEEP }]
        {
            assert!(policy.needs_windows(), "{policy:?}");
        }
    }

    #[test]
    fn each_setting_drives_its_own_action() {
        let mut settings = Settings::default();
        settings.wallpaper.on_focused = Stop;
        settings.wallpaper.on_maximized = Keep;
        settings.wallpaper.on_fullscreen = Mute;
        settings.wallpaper.on_audio = Pause;
        settings.wallpaper.on_battery = Keep;
        settings.wallpaper.on_power_saver = Mute;
        settings.wallpaper.per_monitor = false;
        assert_eq!(
            Policy::from_settings(&settings),
            Policy {
                focused: Stop,
                maximized: Keep,
                fullscreen: Mute,
                audio: Pause,
                battery: Keep,
                power_saver: Mute,
                per_monitor: false,
            }
        );
    }
}
