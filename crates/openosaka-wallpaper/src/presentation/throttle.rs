//! When the wallpaper may draw: what the conditions ask (`pause::Policy`), the pause and the silence that follow over
//! all outputs, the frame cap (`frame.max_fps`, lowered while power is saved) and the steadying of the "another
//! application plays sound" signal. Decisions are reported as changes, which print as their log line; `Presentation`
//! applies them.
use std::{
    fmt,
    time::{Duration, Instant},
};

use openosaka_config::{ConditionAction, Settings};
use openosaka_runtime::{
    pacer::interval,
    power::{Power, frame_cap},
};

use super::pause::{Conditions, Effect, PauseReason, Picture, Policy};

/// How long another application has to play before the wallpaper acts on it: a notification sound is shorter.
const SOUND_STARTS_AFTER: Duration = Duration::from_secs(1);

/// How long the other application has to be silent before the wallpaper comes back: the gap between two tracks.
const SOUND_ENDS_AFTER: Duration = Duration::from_secs(2);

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

/// A change of the pause of the whole wallpaper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PauseChange {
    /// No output is drawn, for `reason` first; `release_gpu` says the presenters and the GPU context go too.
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

/// A change of the silence the conditions ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MuteChange {
    Muted(PauseReason),
    Restored,
}

impl fmt::Display for MuteChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Muted(reason) => write!(f, "sound muted: {reason}"),
            Self::Restored => f.write_str("sound restored"),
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

/// The picture one output gets from `effect`. Nothing freezes an output before it has a picture to keep, except one
/// that another window covers, where nobody would see it.
pub(crate) fn settled(effect: Effect, drawn: bool, covered: bool) -> Picture {
    if drawn || covered { effect.picture } else { Picture::Run }
}

/// Whether "another application plays sound" holds: a sound has to last, and so has the silence after it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AudioGate {
    /// What the system last reported, and since when.
    raw: bool,
    since: Instant,
    playing: bool,
}

impl AudioGate {
    pub(crate) fn new(now: Instant) -> Self {
        Self { raw: false, since: now, playing: false }
    }

    /// The system reports whether another application plays.
    pub(crate) fn report(&mut self, playing: bool, now: Instant) {
        if playing != self.raw {
            self.raw = playing;
            self.since = now;
        }
    }

    pub(crate) fn playing(&self) -> bool {
        self.playing
    }

    /// Applies the passage of time; returns when the answer can change by itself.
    pub(crate) fn update(&mut self, now: Instant) -> Option<Instant> {
        if self.raw == self.playing {
            return None;
        }
        let due = self.since + if self.raw { SOUND_STARTS_AFTER } else { SOUND_ENDS_AFTER };
        if now < due {
            return Some(due);
        }
        self.playing = self.raw;
        None
    }
}

/// The pause, the silence and the frame cap of one running wallpaper.
pub(crate) struct Throttle {
    /// What is observed. A window system writes the fields it can detect.
    pub(crate) conditions: Conditions,
    /// The tray's Pause Wallpaper.
    pub(crate) tray_paused: bool,
    pub(crate) audio: AudioGate,
    policy: Policy,
    cap: FrameCap,
    /// The reason the whole wallpaper is paused for and whether that released the GPU, as last applied.
    paused: Option<(PauseReason, bool)>,
    /// Why the sound is off, as last applied.
    muted: Option<PauseReason>,
    /// The frame cap, as last applied.
    interval: Option<Duration>,
}

impl Throttle {
    pub(crate) fn new(settings: &Settings) -> Self {
        let cap = FrameCap::from_settings(settings);
        Self {
            conditions: Conditions::default(),
            tray_paused: false,
            audio: AudioGate::new(Instant::now()),
            policy: Policy::from_settings(settings),
            cap,
            paused: None,
            muted: None,
            interval: cap.interval(false),
        }
    }

    /// Updates the configured frame cap; `update_cap` applies it against the observed power state.
    pub(crate) fn set_cap(&mut self, settings: &Settings) {
        self.cap = FrameCap::from_settings(settings);
    }

    /// Updates the actions without discarding observed conditions or the applied pause.
    pub(crate) fn set_policy(&mut self, settings: &Settings) {
        self.policy = Policy::from_settings(settings);
    }

    pub(crate) fn policy(&self) -> Policy {
        self.policy
    }

    /// What the conditions of the whole session ask now.
    pub(crate) fn session(&self) -> Effect {
        self.policy.session(&self.conditions, self.audio.playing(), self.tray_paused)
    }

    /// The reason the whole wallpaper is paused for, as last applied.
    pub(crate) fn paused(&self) -> Option<PauseReason> {
        self.paused.map(|(reason, _)| reason)
    }

    /// The frame cap, as last applied.
    pub(crate) fn interval(&self) -> Option<Duration> {
        self.interval
    }

    /// Records what the pictures of the outputs, each with its reason, amount to and reports the change from what was
    /// applied: the wallpaper is paused while none is drawn, and releases the GPU while all are stopped. `software` says
    /// the GPU is a software adapter, which is never released.
    pub(crate) fn update_pause(
        &mut self,
        outputs: impl IntoIterator<Item = (Picture, Option<PauseReason>)>,
        software: bool,
    ) -> Option<PauseChange> {
        let mut weakest = Picture::Stop;
        let mut strongest = (Picture::Run, None);
        let mut any = false;
        for (picture, reason) in outputs {
            any = true;
            weakest = weakest.min(picture);
            if picture > strongest.0 {
                strongest = (picture, reason);
            }
        }
        let paused = strongest
            .1
            .filter(|_| any && weakest > Picture::Run)
            .map(|reason| (reason, weakest == Picture::Stop && !software));
        if paused == self.paused {
            return None;
        }
        self.paused = paused;
        Some(match paused {
            Some((reason, release_gpu)) => PauseChange::Paused { reason, release_gpu },
            None => PauseChange::Resumed,
        })
    }

    /// Records whether the conditions ask for silence and reports the change from what was applied.
    pub(crate) fn update_mute(&mut self, mute: Option<PauseReason>) -> Option<MuteChange> {
        if mute.is_some() == self.muted.is_some() {
            return None;
        }
        self.muted = mute;
        Some(mute.map_or(MuteChange::Restored, MuteChange::Muted))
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

    /// Whether the power state is read at all: when an action or the frame cap depends on it.
    pub(crate) fn polls_power(&self) -> bool {
        self.polls_battery() || self.polls_power_saver()
    }

    fn polls_battery(&self) -> bool {
        self.policy.battery != ConditionAction::Keep || self.cap.adapts()
    }

    fn polls_power_saver(&self) -> bool {
        self.policy.power_saver != ConditionAction::Keep || self.cap.adapts()
    }

    /// Reads the power conditions the actions and the frame cap care about.
    pub(crate) fn poll_power(&mut self, power: &Power) {
        if self.polls_battery() {
            self.conditions.on_battery = power.on_battery();
        }
        if self.polls_power_saver() {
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
    fn a_pause_is_reported_once_per_change_and_only_while_no_output_is_drawn() {
        let mut throttle = Throttle::new(&Settings::default());
        let run = (Picture::Run, None);
        let pause = (Picture::Pause, Some(PauseReason::Maximized));
        let stop = (Picture::Stop, Some(PauseReason::OnBattery));
        assert_eq!(throttle.update_pause([], false), None, "no output, nothing to pause");
        assert_eq!(throttle.update_pause([pause, run], false), None, "one output is still drawn");
        let paused = PauseChange::Paused { reason: PauseReason::Maximized, release_gpu: false };
        assert_eq!(throttle.update_pause([pause, pause], false), Some(paused));
        assert_eq!(throttle.update_pause([pause, pause], false), None, "not reported again");
        let released = PauseChange::Paused { reason: PauseReason::OnBattery, release_gpu: true };
        assert_eq!(throttle.update_pause([stop, stop], false), Some(released));
        assert_eq!(throttle.update_pause([run, stop], false), Some(PauseChange::Resumed));
        assert_eq!(throttle.paused(), None);
    }

    #[test]
    fn the_gpu_is_released_only_when_every_output_is_stopped_and_never_a_software_one() {
        let pause = (Picture::Pause, Some(PauseReason::Maximized));
        let stop = (Picture::Stop, Some(PauseReason::Idle));
        for (outputs, software, release_gpu) in
            [([stop, stop], false, true), ([stop, stop], true, false), ([stop, pause], false, false)]
        {
            let mut throttle = Throttle::new(&Settings::default());
            let change = throttle.update_pause(outputs, software);
            assert_eq!(change, Some(PauseChange::Paused { reason: PauseReason::Idle, release_gpu }), "{software}");
        }
    }

    #[test]
    fn an_output_draws_its_first_frame_before_it_freezes_unless_it_is_covered() {
        let stop = Effect { picture: Picture::Stop, reason: Some(PauseReason::OnBattery), mute: None };
        assert_eq!(settled(stop, false, false), Picture::Run);
        assert_eq!(settled(stop, true, false), Picture::Stop);
        assert_eq!(settled(stop, false, true), Picture::Stop);
    }

    #[test]
    fn silence_is_reported_when_it_starts_and_ends() {
        let mut throttle = Throttle::new(&Settings::default());
        assert_eq!(throttle.update_mute(None), None);
        assert_eq!(
            throttle.update_mute(Some(PauseReason::OtherAudio)),
            Some(MuteChange::Muted(PauseReason::OtherAudio))
        );
        assert_eq!(throttle.update_mute(Some(PauseReason::Focused)), None, "still silent");
        assert_eq!(throttle.update_mute(None), Some(MuteChange::Restored));
    }

    #[test]
    fn a_sound_and_the_silence_after_it_have_to_last() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut gate = AudioGate::new(start);
        gate.report(true, at(0));
        assert_eq!(gate.update(at(500)), Some(at(1000)));
        gate.report(false, at(600));
        assert_eq!(gate.update(at(700)), None, "a short sound never counted");
        gate.report(true, at(1000));
        assert_eq!(gate.update(at(2000)), None);
        assert!(gate.playing());
        gate.report(false, at(3000));
        assert_eq!(gate.update(at(4000)), Some(at(5000)));
        gate.report(true, at(4500));
        assert_eq!(gate.update(at(6000)), None, "the next track started in time");
        assert!(gate.playing());
        gate.report(false, at(7000));
        assert_eq!(gate.update(at(9000)), None);
        assert!(!gate.playing());
    }

    #[test]
    fn the_cap_follows_the_power_state() {
        let capped = settings(|s| {
            s.frame.max_fps = Some(60);
            s.frame.battery_fps = 30;
            s.wallpaper.on_battery = ConditionAction::Keep;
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
