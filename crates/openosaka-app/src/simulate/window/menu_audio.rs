//! Audio assets and playback cadence for the OpenOsaka menu.

use std::time::{Duration, Instant};

use openosaka_menu::host::Cue;

pub(super) const MENU_OPEN: &str = "openosaka-menu/menu_open";
pub(super) const MENU_CLOSE: &str = "openosaka-menu/menu_close";

const BADGE_SPINS: [&str; 4] = [
    "openosaka-menu/badge_spin_1",
    "openosaka-menu/badge_spin_2",
    "openosaka-menu/badge_spin_3",
    "openosaka-menu/badge_spin_4",
];

/// Three takes of the sticker touch, a little apart in pitch, played in turn so a sweep over a shelf reads as a run of
/// touches instead of one sound repeating.
const STICKER_TOUCHES: [&str; 3] =
    ["openosaka-menu/sticker_hover", "openosaka-menu/sticker_hover_2", "openosaka-menu/sticker_hover_3"];

pub(super) const fn member(cue: Cue) -> &'static str {
    match cue {
        Cue::Tab => "openosaka-menu/tab",
        Cue::Section => "openosaka-menu/section",
        Cue::Row => "openosaka-menu/row",
        Cue::ToggleOn => "openosaka-menu/toggle_on",
        Cue::ToggleOff => "openosaka-menu/toggle_off",
        Cue::StepUp => "openosaka-menu/step_up",
        Cue::StepDown => "openosaka-menu/step_down",
        Cue::Apply => "openosaka-menu/apply",
        Cue::Notice => "openosaka-menu/notice",
        Cue::Error => "openosaka-menu/error",
        Cue::Delete => "openosaka-menu/delete",
        Cue::PanelOpen => "openosaka-menu/panel_open",
        Cue::PanelClose => "openosaka-menu/panel_close",
        Cue::Success => "openosaka-menu/success",
        Cue::StickerHover => STICKER_TOUCHES[0],
        Cue::BadgeSpin(combo) => match combo {
            0..=1 => BADGE_SPINS[0],
            2..=3 => BADGE_SPINS[1],
            4..=6 => BADGE_SPINS[2],
            _ => BADGE_SPINS[3],
        },
    }
}

/// One take of each cue, synthesized with sfx-skill 0.5.0 from `sounds/menu/project.json` and encoded as mono Opus.
#[cfg(feature = "audio")]
pub(super) const SOUNDS: &[(&str, &[u8])] = &[
    (member(Cue::Tab), include_bytes!("../../../sounds/menu/tab.opus")),
    (member(Cue::Section), include_bytes!("../../../sounds/menu/section.opus")),
    (member(Cue::Row), include_bytes!("../../../sounds/menu/row.opus")),
    (member(Cue::ToggleOn), include_bytes!("../../../sounds/menu/toggle_on.opus")),
    (member(Cue::ToggleOff), include_bytes!("../../../sounds/menu/toggle_off.opus")),
    (member(Cue::StepUp), include_bytes!("../../../sounds/menu/step_up.opus")),
    (member(Cue::StepDown), include_bytes!("../../../sounds/menu/step_down.opus")),
    (member(Cue::Apply), include_bytes!("../../../sounds/menu/apply.opus")),
    (member(Cue::Notice), include_bytes!("../../../sounds/menu/notice.opus")),
    (member(Cue::Error), include_bytes!("../../../sounds/menu/error.opus")),
    (member(Cue::Delete), include_bytes!("../../../sounds/menu/delete.opus")),
    (member(Cue::PanelOpen), include_bytes!("../../../sounds/menu/panel_open.opus")),
    (member(Cue::PanelClose), include_bytes!("../../../sounds/menu/panel_close.opus")),
    (member(Cue::Success), include_bytes!("../../../sounds/menu/success.opus")),
    (STICKER_TOUCHES[0], include_bytes!("../../../sounds/menu/sticker_hover.opus")),
    (STICKER_TOUCHES[1], include_bytes!("../../../sounds/menu/sticker_hover_2.opus")),
    (STICKER_TOUCHES[2], include_bytes!("../../../sounds/menu/sticker_hover_3.opus")),
    (BADGE_SPINS[0], include_bytes!("../../../sounds/menu/badge_spin_1.opus")),
    (BADGE_SPINS[1], include_bytes!("../../../sounds/menu/badge_spin_2.opus")),
    (BADGE_SPINS[2], include_bytes!("../../../sounds/menu/badge_spin_3.opus")),
    (BADGE_SPINS[3], include_bytes!("../../../sounds/menu/badge_spin_4.opus")),
    (MENU_OPEN, include_bytes!("../../../sounds/menu/menu_open.opus")),
    (MENU_CLOSE, include_bytes!("../../../sounds/menu/menu_close.opus")),
];

/// Space repeatable sounds far enough apart for the player to hear a note before the next one replaces it.
/// Source: the approved step cues have attacks under 25 ms and useful tails past 80 ms.
const REPEAT_INTERVAL: Duration = Duration::from_millis(90);
/// Moving down a list with the arrow keys repeats the row sound. Source: the row cue lasts 75 ms and a key repeats
/// every 30 ms or so.
const ROW_INTERVAL: Duration = Duration::from_millis(70);
/// A sweep over a shelf plays a touch for most tiles it crosses. Source: the sticker touch lasts 85 ms and the lift it
/// follows takes 260 ms, so a longer gap left most tiles that rose silent.
const HOVER_INTERVAL: Duration = Duration::from_millis(60);
/// Rapid badge clicks share one voice but each accent needs time to speak before the next one.
const BADGE_INTERVAL: Duration = Duration::from_millis(48);

#[derive(Default)]
pub(super) struct Feedback {
    last_played: Option<Instant>,
    touches: usize,
}

impl Feedback {
    /// The sound of `cue`: the next take for a sticker touch, the one sound of any other cue.
    pub(super) fn sound(&mut self, cue: Cue) -> &'static str {
        if cue != Cue::StickerHover {
            return member(cue);
        }
        let touch = STICKER_TOUCHES[self.touches % STICKER_TOUCHES.len()];
        self.touches += 1;
        touch
    }

    /// Requests and their synchronous replies can arrive together. Keep the important cue: only one can play.
    pub(super) fn offer(selected: &mut Option<Cue>, cue: Cue) {
        if selected.is_none_or(|other| priority(cue) >= priority(other)) {
            *selected = Some(cue);
        }
    }

    pub(super) fn played(&mut self, now: Instant) {
        self.last_played = Some(now);
    }

    pub(super) fn allow(&mut self, cue: Cue, now: Instant) -> bool {
        let interval = match cue {
            Cue::StickerHover => HOVER_INTERVAL,
            Cue::BadgeSpin(_) => BADGE_INTERVAL,
            Cue::Row => ROW_INTERVAL,
            Cue::Tab | Cue::Section | Cue::StepUp | Cue::StepDown => REPEAT_INTERVAL,
            _ => Duration::ZERO,
        };
        if self.last_played.is_some_and(|previous| now.saturating_duration_since(previous) < interval) {
            return false;
        }
        self.played(now);
        true
    }
}

fn priority(cue: Cue) -> u8 {
    match cue {
        Cue::StickerHover => 0,
        Cue::Tab | Cue::Section | Cue::Row | Cue::StepUp | Cue::StepDown | Cue::BadgeSpin(_) => 1,
        Cue::Notice => 2,
        Cue::Apply | Cue::PanelOpen | Cue::PanelClose => 3,
        Cue::Success => 4,
        // Restoring a mod can toggle it and then move it in the load order in one input.
        Cue::ToggleOn | Cue::ToggleOff => 5,
        Cue::Delete => 6,
        Cue::Error => 7,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rapid_slider_changes_do_not_cut_off_an_error() {
        let mut feedback = Feedback::default();
        let start = Instant::now();
        let mut selected = None;
        for cue in [Cue::StepUp, Cue::Apply, Cue::Error, Cue::StepDown] {
            Feedback::offer(&mut selected, cue);
        }
        assert_eq!(selected, Some(Cue::Error));
        assert!(feedback.allow(Cue::StepUp, start));
        assert!(!feedback.allow(Cue::StepDown, start + REPEAT_INTERVAL - Duration::from_millis(1)));
        assert!(feedback.allow(Cue::StepDown, start + REPEAT_INTERVAL));
        assert!(feedback.allow(Cue::Error, start + REPEAT_INTERVAL));
        assert!(!feedback.allow(Cue::StepUp, start + REPEAT_INTERVAL));
    }

    #[test]
    fn special_feedback_keeps_its_intended_cadence() {
        let start = Instant::now();
        let mut feedback = Feedback::default();
        assert!(feedback.allow(Cue::StickerHover, start));
        assert!(!feedback.allow(Cue::StickerHover, start + HOVER_INTERVAL - Duration::from_millis(1)));
        assert!(feedback.allow(Cue::StickerHover, start + HOVER_INTERVAL));
        assert!(feedback.allow(Cue::BadgeSpin(2), start + HOVER_INTERVAL + BADGE_INTERVAL));
        assert_ne!(member(Cue::BadgeSpin(1)), member(Cue::BadgeSpin(8)));
        let touches: Vec<_> = (0..4).map(|_| feedback.sound(Cue::StickerHover)).collect();
        assert_eq!(touches[0], touches[3], "the takes come round");
        assert_ne!(touches[0], touches[1]);
        assert_ne!(touches[1], touches[2]);
        assert_eq!(feedback.sound(Cue::Row), member(Cue::Row));
        assert_ne!(member(Cue::Tab), member(Cue::Section));
        assert_ne!(member(Cue::Section), member(Cue::Row));

        let mut cue = None;
        Feedback::offer(&mut cue, Cue::ToggleOff);
        Feedback::offer(&mut cue, Cue::Success);
        assert_eq!(cue, Some(Cue::ToggleOff), "moving a mod after toggling it does not mask the switch");
        Feedback::offer(&mut cue, Cue::Error);
        assert_eq!(cue, Some(Cue::Error));
    }

    #[cfg(feature = "audio")]
    #[test]
    fn shipped_menu_sounds_play_on_a_paused_engine_and_respect_mute() {
        use openosaka_audio::{Audio, VoicePolicy};
        use openosaka_content::{CUES, sound};

        let mut members: Vec<_> = CUES
            .iter()
            .map(|&(_, name)| sound::Member { name: name.into(), channels: 1, sample_rate: 48_000, samples: vec![0] })
            .collect();
        for &(name, data) in SOUNDS {
            let sound = sound::decode_opus_sound(name, data).expect("the shipped cue decodes");
            assert_eq!(sound.channels, 1, "{name}");
            assert!(sound.samples.iter().any(|sample| *sample != 0), "{name} is not silent");
            members.push(sound);
        }
        let engine = Audio::open_virtual(50, VoicePolicy::ReplacePrimary, members).expect("virtual audio device");
        let now = Instant::now();
        engine.set_paused(true, now);
        for &(name, _) in SOUNDS {
            assert!(engine.play_interface_cue(name), "{name} plays while paused");
            assert_eq!(engine.playing(), 1, "{name} uses the same menu bus");
        }
        engine.set_muted(true, now);
        assert!(!engine.play_interface_cue(member(Cue::StepUp)));
        assert_eq!(engine.playing(), 0);
    }
}
