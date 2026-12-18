//! The monitors an X11 wallpaper covers: what the X server reports for each one and which of them `wallpaper.output` selects.

use winit::dpi::{PhysicalPosition, PhysicalSize};

use crate::run::output_selected;

/// A monitor and its rectangle in X11 screen pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Monitor {
    /// The RandR output name, e.g. `DP-1`.
    pub name: String,
    pub position: PhysicalPosition<i32>,
    pub size: PhysicalSize<u32>,
}

/// The monitors `wanted` selects (`None` and `"all"` select every one), or why none is.
pub(super) fn select(mut all: Vec<Monitor>, wanted: Option<&str>) -> Result<Vec<Monitor>, String> {
    let wanted = wanted.filter(|name| *name != "all");
    if all.iter().any(|monitor| output_selected(wanted, &monitor.name)) {
        all.retain(|monitor| output_selected(wanted, &monitor.name));
        return Ok(all);
    }
    match wanted {
        Some(wanted) => {
            let names: Vec<&str> = all.iter().map(|monitor| monitor.name.as_str()).collect();
            Err(format!("wallpaper.output {wanted:?} matches no monitor (available: {})", names.join(", ")))
        }
        None => Err("the X server reports no monitor".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(name: &str, x: i32) -> Monitor {
        Monitor { name: name.to_owned(), position: PhysicalPosition::new(x, 0), size: PhysicalSize::new(1920, 1080) }
    }

    fn check(wanted: Option<&str>, expected: Result<&[&str], &str>) {
        let all = vec![monitor("DP-1", 0), monitor("HDMI-A-1", 1920)];
        let chosen =
            select(all, wanted).map(|chosen| chosen.into_iter().map(|monitor| monitor.name).collect::<Vec<_>>());
        match (chosen, expected) {
            (Ok(chosen), Ok(expected)) => assert_eq!(chosen, expected, "wanted {wanted:?}"),
            (Err(error), Err(expected)) => assert!(error.contains(expected), "wanted {wanted:?}: {error}"),
            (chosen, expected) => panic!("wanted {wanted:?}: got {chosen:?}, expected {expected:?}"),
        }
    }

    #[test]
    fn the_output_setting_picks_every_monitor_or_one_by_name() {
        check(None, Ok(&["DP-1", "HDMI-A-1"]));
        check(Some("all"), Ok(&["DP-1", "HDMI-A-1"]));
        check(Some("HDMI-A-1"), Ok(&["HDMI-A-1"]));
        check(Some("HDMI-A-1,DP-1"), Ok(&["DP-1", "HDMI-A-1"]));
        check(Some("hdmi-a-1"), Err("available: DP-1, HDMI-A-1"));
    }

    #[test]
    fn a_server_without_monitors_is_an_error() {
        assert!(select(Vec::new(), None).is_err());
    }
}
