//! The window's frame cap on battery (`display.battery_fps`): the power state is read every [`POLL`], and the cap in force
//! is `display.max_fps` lowered to the battery cap while the computer runs on battery or in the power-saving mode.
//! Original pacing and capture runs never follow it: the first ties the game speed to the frame rate, the second must
//! produce the frame the simulation asks for.
use std::time::{Duration, Instant};

use openosaka_config::Pacing;
use openosaka_runtime::power::{POLL, Power, frame_cap};

/// The time between two frames at a cap of `fps` frames per second (`None` = no cap).
pub(super) fn interval(fps: Option<u32>) -> Option<Duration> {
    fps.map(|fps| Duration::from_secs_f64(1.0 / f64::from(fps)))
}

/// Whether a run follows the battery cap: the setting is on, the game paces itself (modern) and no frame is being
/// captured.
pub(super) fn follows(pacing: Pacing, capturing: bool, battery_fps: u32) -> bool {
    battery_fps > 0 && pacing == Pacing::Modern && !capturing
}

/// Reads the power state on a timer and keeps the frame cap that follows from it.
pub(super) struct BatteryCap {
    power: Power,
    user_fps: Option<u32>,
    battery_fps: u32,
    due: Instant,
    cap: Option<u32>,
}

impl BatteryCap {
    /// Reads the power state now, so a game that starts on battery is capped from its first frame.
    pub(super) fn new(power: Power, user_fps: Option<u32>, battery_fps: u32, now: Instant) -> Self {
        let cap = frame_cap(user_fps, battery_fps, power.saving());
        Self { power, user_fps, battery_fps, due: now + POLL, cap }
    }

    /// The cap in force, in frames per second (`None` = none).
    pub(super) fn cap(&self) -> Option<u32> {
        self.cap
    }

    /// When the power state is next read.
    pub(super) fn due(&self) -> Instant {
        self.due
    }

    /// Reads the power state when its time has come. Returns the new cap when it changed.
    pub(super) fn poll(&mut self, now: Instant) -> Option<Option<u32>> {
        if now < self.due {
            return None;
        }
        self.due = now + POLL;
        let cap = frame_cap(self.user_fps, self.battery_fps, self.power.saving());
        if cap == self.cap {
            return None;
        }
        self.cap = cap;
        Some(cap)
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Duration};

    use openosaka_testkit::Scratch;

    use super::*;

    /// A fixture tree of a laptop: one battery and one mains supply, `online` 1 or 0.
    fn laptop(scratch: &Scratch, online: bool) -> Power {
        for (file, text) in [
            ("sys/class/power_supply/BAT0/type", "Battery\n"),
            ("sys/class/power_supply/AC/type", "Mains\n"),
            ("sys/class/power_supply/AC/online", if online { "1\n" } else { "0\n" }),
        ] {
            let path = scratch.join(file);
            fs::create_dir_all(path.parent().expect("fixture paths have a parent")).expect("fixture directory");
            fs::write(path, text).expect("fixture file");
        }
        Power::at(scratch.to_path_buf())
    }

    #[test]
    fn only_a_modern_run_that_is_not_capturing_with_the_setting_on_follows_the_battery() {
        assert!(follows(Pacing::Modern, false, 30));
        assert!(!follows(Pacing::Modern, false, 0), "0 is no cap");
        assert!(!follows(Pacing::Original, false, 30), "the frame rate is the game speed");
        assert!(!follows(Pacing::Modern, true, 30), "a capture is the frame the simulation asks for");
    }

    #[test]
    fn the_cap_follows_the_power_source_at_each_poll_and_not_between() {
        let scratch = Scratch::new("battery-cap-follow");
        let t0 = Instant::now();
        let mut cap = BatteryCap::new(laptop(&scratch, true), Some(60), 30, t0);
        assert_eq!(cap.cap(), Some(60), "on mains the user's cap holds");
        laptop(&scratch, false);
        assert_eq!(cap.poll(t0 + POLL - Duration::from_millis(1)), None, "not read before its time");
        assert_eq!(cap.poll(t0 + POLL), Some(Some(30)), "unplugged: capped at the next poll");
        assert_eq!(cap.cap(), Some(30));
        assert_eq!(cap.poll(t0 + POLL * 2), None, "unchanged");
        laptop(&scratch, true);
        assert_eq!(cap.poll(t0 + POLL * 3), Some(Some(60)), "plugged in: lifted at the next poll");
    }

    #[test]
    fn a_game_that_starts_on_battery_is_capped_from_its_first_frame() {
        let scratch = Scratch::new("battery-cap-start");
        let cap = BatteryCap::new(laptop(&scratch, false), Some(60), 30, Instant::now());
        assert_eq!(cap.cap(), Some(30));
    }

    #[test]
    fn the_power_saving_mode_caps_a_game_on_mains_and_a_lower_user_cap_stays() {
        let scratch = Scratch::new("battery-cap-saver");
        let power = laptop(&scratch, true);
        let path = scratch.join("sys/firmware/acpi/platform_profile");
        fs::create_dir_all(path.parent().expect("fixture paths have a parent")).expect("fixture directory");
        fs::write(&path, "low-power\n").expect("fixture file");
        let t0 = Instant::now();
        assert_eq!(BatteryCap::new(power.clone(), Some(60), 30, t0).cap(), Some(30), "power saver on mains");
        assert_eq!(BatteryCap::new(power.clone(), None, 30, t0).cap(), Some(30), "uncapped becomes capped");
        assert_eq!(BatteryCap::new(power, Some(24), 30, t0).cap(), Some(24), "a lower user cap stays");
    }
}
