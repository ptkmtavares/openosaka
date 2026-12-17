//! Platform-neutral decisions of the Windows wallpaper frontend: desktop layout choice, monitor
//! selection, rectangle math, what the shell and power notices mean for the shared pause policy, and the retry
//! schedule. No Win32 calls, so the unit tests also run on Linux. Whether the real shell behaves as these functions
//! assume is UNKNOWN until a native Windows run.
use std::time::{Duration, Instant};

use openosaka_config::MouseButton;

use crate::pause::Conditions;

/// A native window handle value.
pub(super) type Hwnd = isize;

/// Selects the Windows 11 24H2 shell layout, with WorkerW under Progman (LIKELY, unverified).
pub(super) const WIN11_24H2_BUILD: u32 = 26100;

/// Coarse timer for the shell/session state poll; the only wake-up while presentation is paused.
pub(super) const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Pixel rectangle, `right`/`bottom` exclusive, like Win32 `RECT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub(super) fn at(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self { left: x, top: y, right: x.saturating_add_unsigned(width), bottom: y.saturating_add_unsigned(height) }
    }

    pub(super) fn width(&self) -> u32 {
        self.right.saturating_sub(self.left).max(0) as u32
    }

    pub(super) fn height(&self) -> u32 {
        self.bottom.saturating_sub(self.top).max(0) as u32
    }

    /// Whether `point` lies inside, `right` and `bottom` excluded.
    pub(super) fn contains(&self, (x, y): (i32, i32)) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }

    /// The same rectangle in a coordinate system whose origin is `origin` (screen coordinates),
    /// e.g. a child window's position inside its parent's client area.
    pub(super) fn relative_to(self, origin: (i32, i32)) -> Self {
        Self {
            left: self.left.saturating_sub(origin.0),
            top: self.top.saturating_sub(origin.1),
            right: self.right.saturating_sub(origin.0),
            bottom: self.bottom.saturating_sub(origin.1),
        }
    }

    /// Whether this rectangle covers all of `other`.
    pub(super) fn covers(&self, other: Rect) -> bool {
        self.left <= other.left && self.top <= other.top && self.right >= other.right && self.bottom >= other.bottom
    }
}

/// A display and its rectangle in virtual-desktop pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Monitor {
    /// Win32 device name, e.g. `\\.\DISPLAY1`.
    pub name: String,
    pub rect: Rect,
}

pub(super) fn names_match(wanted: &str, name: &str) -> bool {
    wanted.trim_start_matches(r"\\.\").eq_ignore_ascii_case(name.trim_start_matches(r"\\.\"))
}

/// `wallpaper.output`: `None` selects every monitor; names, one or several separated by commas, select those
/// (`DISPLAY1` and `\\.\DISPLAY1` are the same, case-insensitive).
pub(super) fn select_monitors(mut all: Vec<Monitor>, wanted: Option<&str>) -> Result<Vec<Monitor>, String> {
    let Some(wanted) = wanted else {
        return if all.is_empty() { Err("no monitors found".to_owned()) } else { Ok(all) };
    };
    let named =
        |monitor: &Monitor| openosaka_config::output_names(wanted).iter().any(|name| names_match(name, &monitor.name));
    if all.iter().any(named) {
        all.retain(named);
        Ok(all)
    } else {
        let names: Vec<&str> = all.iter().map(|monitor| monitor.name.as_str()).collect();
        Err(format!("wallpaper.output {wanted:?} matches no monitor (available: {})", names.join(", ")))
    }
}

/// Undocumented Progman spawn requests tried in order, with the legacy form last.
pub(super) const SPAWN_VARIANTS: [(usize, isize); 3] = [(0xD, 1), (0xD, 0), (0, 0)];

/// What the shell window tree looked like when probed (after the 0x052C message).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Probe {
    pub progman: Option<Hwnd>,
    /// Classic: the top-level `WorkerW` that follows the window hosting `SHELLDLL_DefView`.
    pub classic_worker: Option<Hwnd>,
    /// 24H2: a `WorkerW` that is a child of Progman.
    pub progman_worker: Option<Hwnd>,
    pub progman_defview: Option<Hwnd>,
    /// Top-level window hosting the icon view, if found during enumeration.
    pub classic_icon_host: Option<Hwnd>,
    /// SendMessageTimeout return and last error for each attempted spawn message.
    pub spawn_results: [(isize, u32); SPAWN_VARIANTS.len()],
    pub spawn_attempts: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    /// Child of the classic top-level WorkerW (behind the desktop icons).
    Classic { parent: Hwnd },
    /// Layered child of Progman placed just below `SHELLDLL_DefView` (`None` = bottom of the children).
    ProgmanChild { parent: Hwnd, below: Option<Hwnd> },
}

impl Layout {
    pub(super) fn parent(&self) -> Hwnd {
        match *self {
            Layout::Classic { parent } | Layout::ProgmanChild { parent, .. } => parent,
        }
    }

    pub(super) fn layered(&self) -> bool {
        matches!(self, Layout::ProgmanChild { .. })
    }
}

/// Selects a known shell hierarchy, preferring the layout associated with the reported build.
/// Direct Progman parenting without a WorkerW is a fallback whose presentation is unverified.
pub(super) fn choose_layout(probe: &Probe, build: u32) -> Result<Layout, String> {
    let classic = probe.classic_worker.map(|parent| Layout::Classic { parent });
    let child = probe
        .progman
        .zip(probe.progman_worker)
        .zip(probe.progman_defview)
        .map(|((parent, _), below)| Layout::ProgmanChild { parent, below: Some(below) });
    let (first, second) = if build >= WIN11_24H2_BUILD { (child, classic) } else { (classic, child) };
    let fallback = probe
        .progman
        .zip(probe.progman_defview)
        .map(|(parent, below)| Layout::ProgmanChild { parent, below: Some(below) });
    first.or(second).or(fallback).ok_or_else(|| {
        format!(
            "no safe desktop wallpaper host (Windows build {build}, Progman {:?}, icon host {:?}, \
             classic WorkerW {:?}, Progman WorkerW {:?}, Progman DefView {:?}, \
             0x052C results {:?})",
            probe.progman,
            probe.classic_icon_host,
            probe.classic_worker,
            probe.progman_worker,
            probe.progman_defview,
            &probe.spawn_results[..probe.spawn_attempts]
        )
    })
}

/// A message the hidden helper window forwards to the event loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Notice {
    /// `TaskbarCreated`: Explorer restarted; the old WorkerW and our child are gone.
    ExplorerRestarted,
    /// `WM_DISPLAYCHANGE`: resolution or topology changed.
    DisplayChange,
    SessionLock(bool),
    DisplayOff(bool),
    /// `GUID_ACDC_POWER_SOURCE`: the computer runs on battery (DC).
    OnBattery(bool),
    BatterySaver(bool),
    EnergySaver(bool),
}

const WTS_SESSION_LOCK: usize = 7;
const WTS_SESSION_UNLOCK: usize = 8;

/// `WM_WTSSESSION_CHANGE` wParam: `Some(true)` lock, `Some(false)` unlock.
pub(super) fn session_lock(wparam: usize) -> Option<bool> {
    match wparam {
        WTS_SESSION_LOCK => Some(true),
        WTS_SESSION_UNLOCK => Some(false),
        _ => None,
    }
}

/// `SHQueryUserNotificationState` 1, `QUNS_NOT_PRESENT`: a screen saver is displayed, the session is locked or a
/// fast-user-switching session is not active.
const SHELL_NOT_PRESENT: i32 = 1;

/// Whether `SHQueryUserNotificationState` says a full-screen application runs: 2 busy, 3 D3D full screen, 4
/// presentation mode. The state is for the whole session: it does not say on which monitor.
pub(super) fn is_fullscreen_state(shell: Option<i32>) -> bool {
    matches!(shell, Some(2..=4))
}

/// Whether a full-screen application hides `monitor`: the window in front, while one runs (`foreground`, from
/// `is_fullscreen_state`; else `None`), covers it. A full-screen window that is not in front is not seen, so the
/// wallpaper keeps drawing under it.
pub(super) fn fullscreen_hides(foreground: Option<Rect>, monitor: Rect) -> bool {
    foreground.is_some_and(|window| window.covers(monitor))
}

/// Whether a full-screen application hides every one of the wallpaper's monitors, which is when the whole wallpaper
/// pauses (an output that is hidden while another shows is only left undrawn). As on Linux, where the pause holds
/// when every output is covered.
pub(super) fn fullscreen_hides_all(foreground: Option<Rect>, monitors: impl IntoIterator<Item = Rect>) -> bool {
    let mut monitors = monitors.into_iter().peekable();
    monitors.peek().is_some() && monitors.all(|monitor| fullscreen_hides(foreground, monitor))
}

/// What the shell and the power notices report. `conditions` maps them onto what the pause policy (`crate::pause`)
/// decides over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PauseInputs {
    /// `SHQueryUserNotificationState`: 1 not present, 2 busy (full-screen app), 3 D3D full screen, 4 presentation mode.
    pub shell: Option<i32>,
    /// A full-screen application hides every wallpaper monitor (`fullscreen_hides_all`); the shell state alone does
    /// not say on which monitor the application runs.
    pub fullscreen: bool,
    pub locked: bool,
    pub display_off: bool,
    pub idle: bool,
    pub on_battery: bool,
    pub battery_saver: bool,
    pub energy_saver: bool,
}

impl PauseInputs {
    pub(super) fn conditions(&self) -> Conditions {
        Conditions {
            locked: self.locked || self.shell == Some(SHELL_NOT_PRESENT),
            display_off: self.display_off,
            idle: self.idle,
            fullscreen: self.fullscreen,
            on_battery: self.on_battery,
            power_saver: self.battery_saver || self.energy_saver,
        }
    }

    /// Applies a notice; returns whether it was a pause input.
    pub(super) fn apply(&mut self, notice: Notice) -> bool {
        match notice {
            Notice::SessionLock(on) => self.locked = on,
            Notice::DisplayOff(on) => self.display_off = on,
            Notice::OnBattery(on) => self.on_battery = on,
            Notice::BatterySaver(on) => self.battery_saver = on,
            Notice::EnergySaver(on) => self.energy_saver = on,
            Notice::ExplorerRestarted | Notice::DisplayChange => return false,
        }
        true
    }
}

/// How long ago the last input was, from two 32-bit millisecond tick counts (`GetTickCount` and the `dwTime` of
/// `GetLastInputInfo`). They wrap after about 49.7 days; the wrapping difference stays right across it.
pub(super) fn idle_for(now_ms: u32, last_input_ms: u32) -> Duration {
    Duration::from_millis(u64::from(now_ms.wrapping_sub(last_input_ms)))
}

/// Delay before attach attempt `attempt` (0-based) after a failure; `None` = give up.
pub(super) fn retry_delay(attempt: u32) -> Option<Duration> {
    const MAX_ATTEMPTS: u32 = 12;
    const RETRY_BASE_MS: u64 = 500;
    const MAX_BACKOFF_SHIFT: u32 = 3;
    (attempt < MAX_ATTEMPTS).then(|| Duration::from_millis(RETRY_BASE_MS << attempt.min(MAX_BACKOFF_SHIFT)))
}

/// While a probe runs, ignore a retry deadline that may already have passed, avoiding a busy event loop.
pub(super) fn attach_wake(retry: Option<Instant>, probing: bool, now: Instant) -> Option<Instant> {
    /// Poll a running shell probe without holding the window event loop.
    const PROBE_POLL_INTERVAL: Duration = Duration::from_millis(50);
    if probing { Some(now + PROBE_POLL_INTERVAL) } else { retry }
}

/// The top-level window classes of the desktop: the shell window and the helper that holds the icons or the wallpaper.
/// A pointer over a window whose top-level ancestor has one of these is over the visible desktop; over anything else
/// (an application, the taskbar, a menu) something is on top of it.
const DESKTOP_CLASSES: [&str; 2] = ["Progman", "WorkerW"];

/// Whether a top-level window whose class name is the UTF-16 `class` is the desktop. Compared as read from Win32, so a
/// click or a wheel notch allocates nothing.
pub(super) fn is_desktop_class(class: &[u16]) -> bool {
    DESKTOP_CLASSES.iter().any(|desktop| desktop.encode_utf16().eq(class.iter().copied()))
}

/// The button the raw `DeviceEvent::Button` index is. Raw input names the physical buttons (0 left, 1 right, 2 middle);
/// with the system's swapped-buttons setting the physical right one is the primary, "left" to the window's own mouse
/// messages and so to the bindings. Other buttons are no binding's.
pub(super) fn button_of(index: u32, swapped: bool) -> Option<MouseButton> {
    match (index, swapped) {
        (0, false) | (1, true) => Some(MouseButton::Left),
        (1, false) | (0, true) => Some(MouseButton::Right),
        (2, _) => Some(MouseButton::Middle),
        _ => None,
    }
}

/// The output whose rectangle holds `point` (virtual-desktop pixels), and the point in that output's own pixels.
pub(super) fn locate(rects: impl IntoIterator<Item = Rect>, point: (i32, i32)) -> Option<(usize, (f64, f64))> {
    let (index, rect) = rects.into_iter().enumerate().find(|(_, rect)| rect.contains(point))?;
    Some((index, (f64::from(point.0 - rect.left), f64::from(point.1 - rect.top))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pause::{PauseReason, Policy};

    fn monitor(name: &str, x: i32, y: i32, w: u32, h: u32) -> Monitor {
        Monitor { name: name.to_owned(), rect: Rect::at(x, y, w, h) }
    }

    #[test]
    fn rect_math_handles_negative_virtual_desktop_origins() {
        let left = Rect::at(-1920, 0, 1920, 1080);
        assert_eq!((left.width(), left.height()), (1920, 1080));
        // Parent (WorkerW) spans the virtual desktop starting at (-1920, 0).
        let rel = left.relative_to((-1920, 0));
        assert_eq!(rel, Rect { left: 0, top: 0, right: 1920, bottom: 1080 });
        let right = Rect::at(0, -200, 2560, 1440).relative_to((-1920, -200));
        assert_eq!((right.left, right.top), (1920, 0));
        assert_eq!(Rect { left: 5, top: 5, right: 1, bottom: 1 }.width(), 0);
        let extreme = Rect { left: i32::MIN, top: i32::MAX, right: i32::MAX, bottom: i32::MIN };
        assert_eq!(
            extreme.relative_to((i32::MAX, i32::MIN)),
            Rect { left: i32::MIN, top: i32::MAX, right: 0, bottom: 0 }
        );
    }

    #[test]
    fn monitor_selection_all_named_and_missing() {
        let all = vec![monitor(r"\\.\DISPLAY1", 0, 0, 1920, 1080), monitor(r"\\.\DISPLAY2", 1920, 0, 2560, 1440)];
        assert_eq!(select_monitors(all.clone(), None).unwrap().len(), 2);
        assert_eq!(select_monitors(all.clone(), Some("display2")).unwrap()[0].rect.width(), 2560);
        assert_eq!(select_monitors(all.clone(), Some(r"\\.\DISPLAY1")).unwrap()[0].name, r"\\.\DISPLAY1");
        let both = select_monitors(all.clone(), Some(r"display1, \\.\DISPLAY2")).unwrap();
        assert_eq!(both.len(), 2, "names separated by commas select each of them");
        let error = select_monitors(all, Some("DP-1")).unwrap_err();
        assert!(error.contains("DISPLAY1") && error.contains("DP-1"), "{error}");
        assert!(select_monitors(Vec::new(), None).is_err());
    }

    #[test]
    fn layout_prefers_the_build_appropriate_shape_and_falls_back() {
        let both = Probe {
            progman: Some(1),
            classic_worker: Some(2),
            progman_worker: Some(3),
            progman_defview: Some(4),
            ..Probe::default()
        };
        assert_eq!(choose_layout(&both, 22631).unwrap(), Layout::Classic { parent: 2 });
        assert_eq!(choose_layout(&both, 26100).unwrap(), Layout::ProgmanChild { parent: 1, below: Some(4) });
        let classic_only = Probe { progman: Some(1), classic_worker: Some(2), ..Probe::default() };
        assert_eq!(choose_layout(&classic_only, 26100).unwrap(), Layout::Classic { parent: 2 });
        let child_only =
            Probe { progman: Some(1), progman_worker: Some(3), progman_defview: Some(4), ..Probe::default() };
        assert_eq!(choose_layout(&child_only, 19045).unwrap(), Layout::ProgmanChild { parent: 1, below: Some(4) });
        let no_worker = Probe { progman: Some(1), progman_defview: Some(4), ..Probe::default() };
        assert_eq!(choose_layout(&no_worker, 26100).unwrap(), Layout::ProgmanChild { parent: 1, below: Some(4) });
        let no_icon_view = Probe { progman: Some(1), progman_worker: Some(3), ..Probe::default() };
        assert!(choose_layout(&no_icon_view, 26100).is_err());
        assert!(choose_layout(&Probe::default(), 26100).unwrap_err().contains("Progman"));
        assert!(choose_layout(&Probe { progman: Some(1), ..Probe::default() }, 26100).unwrap_err().contains("WorkerW"));
        assert!(choose_layout(&child_only, 26100).unwrap().layered());
        assert!(choose_layout(&no_worker, 26100).unwrap().layered());
        assert!(!choose_layout(&classic_only, 26100).unwrap().layered());
    }

    /// A monitor is hidden when the window in front covers it; the wallpaper pauses only when every monitor is hidden.
    #[test]
    fn a_full_screen_window_pauses_the_wallpaper_only_when_it_hides_every_monitor() {
        let (left, right) = (Rect::at(0, 0, 1920, 1080), Rect::at(1920, 0, 1920, 1080));
        let both = Rect::at(0, 0, 3840, 1080);
        for (foreground, monitors, hides) in [
            (Some(left), vec![left, right], false),
            (Some(right), vec![left, right], false),
            (Some(left), vec![left], true),
            (Some(left), vec![right], false),
            (Some(both), vec![left, right], true),
            (Some(both), vec![right], true),
            (None, vec![left, right], false),
            (Some(both), vec![], false),
        ] {
            assert_eq!(
                fullscreen_hides_all(foreground, monitors.iter().copied()),
                hides,
                "{foreground:?} {monitors:?}"
            );
        }
        assert!(is_fullscreen_state(Some(2)) && is_fullscreen_state(Some(4)));
        assert!(!is_fullscreen_state(Some(1)) && !is_fullscreen_state(Some(5)) && !is_fullscreen_state(None));
        // Each monitor is judged alone: the one under the application is left undrawn, the other keeps drawing.
        assert!(fullscreen_hides(Some(left), left) && !fullscreen_hides(Some(left), right));
        assert!(fullscreen_hides(Some(both), left) && fullscreen_hides(Some(both), right));
        assert!(!fullscreen_hides(None, left));
    }

    #[test]
    fn shell_states_and_notices_map_onto_the_pause_conditions() {
        let all = Policy { fullscreen: true, on_battery: true, power_saver: true };
        let none = Policy { fullscreen: false, on_battery: false, power_saver: false };
        let mut inputs = PauseInputs::default();
        assert_eq!(all.reason(&inputs.conditions()), None);
        for state in [5, 6, 7] {
            inputs.shell = Some(state);
            assert_eq!(all.reason(&inputs.conditions()), None, "state {state}");
        }
        // State 1 is a screen saver or a lock: always a pause. States 2 to 4 are a full-screen application.
        inputs.shell = Some(1);
        assert_eq!(all.reason(&inputs.conditions()), Some(PauseReason::SessionLocked));
        assert_eq!(none.reason(&inputs.conditions()), Some(PauseReason::SessionLocked));
        for state in 2..=4 {
            inputs.shell = Some(state);
            assert_eq!(all.reason(&inputs.conditions()), None, "state {state}: the shell does not say which monitor");
        }
        inputs.fullscreen = true;
        assert_eq!(all.reason(&inputs.conditions()), Some(PauseReason::Fullscreen));
        assert_eq!(none.reason(&inputs.conditions()), None);
        inputs.fullscreen = false;
        inputs.shell = None;
        for (on, off, reason) in [
            (Notice::OnBattery(true), Notice::OnBattery(false), PauseReason::OnBattery),
            (Notice::BatterySaver(true), Notice::BatterySaver(false), PauseReason::PowerSaver),
            (Notice::EnergySaver(true), Notice::EnergySaver(false), PauseReason::PowerSaver),
        ] {
            assert!(inputs.apply(on));
            assert_eq!(all.reason(&inputs.conditions()), Some(reason), "{on:?}");
            assert_eq!(none.reason(&inputs.conditions()), None, "{on:?}");
            assert!(inputs.apply(off));
            assert_eq!(all.reason(&inputs.conditions()), None, "{off:?}");
        }
        // Battery saver and energy saver are two inputs of one condition: it holds while either does.
        inputs.apply(Notice::BatterySaver(true));
        inputs.apply(Notice::EnergySaver(true));
        inputs.apply(Notice::BatterySaver(false));
        assert_eq!(all.reason(&inputs.conditions()), Some(PauseReason::PowerSaver));
        inputs.apply(Notice::EnergySaver(false));
        assert_eq!(all.reason(&inputs.conditions()), None);
        assert!(inputs.apply(Notice::SessionLock(true)));
        assert_eq!(none.reason(&inputs.conditions()), Some(PauseReason::SessionLocked));
        assert!(inputs.apply(Notice::DisplayOff(true)) && inputs.apply(Notice::SessionLock(false)));
        assert_eq!(none.reason(&inputs.conditions()), Some(PauseReason::DisplayOff));
        assert!(!inputs.apply(Notice::ExplorerRestarted));
        assert_eq!(session_lock(7), Some(true));
        assert_eq!(session_lock(8), Some(false));
        assert_eq!(session_lock(1), None);
    }

    #[test]
    fn idleness_is_the_wrapping_difference_of_two_tick_counts() {
        assert_eq!(idle_for(10_000, 4_000), Duration::from_secs(6));
        assert_eq!(idle_for(4_000, 4_000), Duration::ZERO);
        // The tick count wrapped between the last input and now: 1 s before the wrap, 2 s after it.
        assert_eq!(idle_for(2_000, u32::MAX - 999), Duration::from_millis(3_000));
    }

    #[test]
    fn retry_backs_off_and_gives_up() {
        assert_eq!(retry_delay(0), Some(Duration::from_millis(500)));
        assert_eq!(retry_delay(1), Some(Duration::from_secs(1)));
        assert_eq!(retry_delay(2), Some(Duration::from_secs(2)));
        assert_eq!(retry_delay(3), Some(Duration::from_secs(4)));
        assert_eq!(retry_delay(11), Some(Duration::from_secs(4)));
        assert_eq!(retry_delay(12), None);
    }

    #[test]
    fn a_running_probe_does_not_spin_on_an_expired_attach_retry() {
        let now = Instant::now();
        let expired = now - Duration::from_secs(1);
        assert_eq!(attach_wake(Some(expired), false, now), Some(expired));
        assert!(attach_wake(Some(expired), true, now).unwrap() > now);
        assert!(attach_wake(None, true, now).unwrap() > now);
        assert_eq!(attach_wake(None, false, now), None);
    }

    #[test]
    fn the_desktop_is_the_whole_class_name_and_nothing_longer_or_shorter() {
        for (class, desktop) in [
            ("Progman", true),
            ("WorkerW", true),
            ("Shell_TrayWnd", false),
            ("WorkerWX", false),
            ("Progma", false),
            ("progman", false),
            ("", false),
        ] {
            let units: Vec<u16> = class.encode_utf16().collect();
            assert_eq!(is_desktop_class(&units), desktop, "{class:?}");
        }
    }

    #[test]
    fn the_raw_buttons_follow_the_swapped_buttons_setting() {
        use MouseButton::{Left, Middle, Right};
        for (index, swapped, button) in [
            (0, false, Some(Left)),
            (1, false, Some(Right)),
            (0, true, Some(Right)),
            (1, true, Some(Left)),
            (2, false, Some(Middle)),
            (2, true, Some(Middle)),
            (3, false, None),
            (4, true, None),
        ] {
            assert_eq!(button_of(index, swapped), button, "button {index}, swapped {swapped}");
        }
    }

    #[test]
    fn the_cursor_is_located_on_the_output_that_holds_it_in_that_outputs_pixels() {
        let rects = [Rect::at(0, 0, 1920, 1080), Rect::at(-1920, 0, 1920, 1080)];
        for (point, expected) in [
            ((10, 20), Some((0, (10.0, 20.0)))),
            ((-1, 5), Some((1, (1919.0, 5.0)))),
            ((-1920, 0), Some((1, (0.0, 0.0)))),
            ((1919, 1079), Some((0, (1919.0, 1079.0)))),
            ((1920, 10), None),
            ((10, 1080), None),
            ((-1921, 10), None),
        ] {
            assert_eq!(locate(rects, point), expected, "{point:?}");
        }
    }
}
