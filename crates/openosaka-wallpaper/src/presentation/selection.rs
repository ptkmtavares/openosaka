//! Which monitors `wallpaper.output` asks for.

/// The monitors the wallpaper covers: all of them, or those named.
#[derive(Debug)]
pub(crate) struct Selection {
    /// `wallpaper.output` as written; `None` is every monitor.
    wanted: Option<String>,
    names: Vec<String>,
    /// Whether a listed name means the monitor's: window systems differ in prefixes and case.
    same: fn(&str, &str) -> bool,
    /// The listed names last reported as not connected.
    missing: Vec<String>,
}

impl Selection {
    pub(crate) fn new(wanted: Option<&str>, same: fn(&str, &str) -> bool) -> Self {
        Self {
            wanted: wanted.map(str::to_owned),
            names: wanted.map(openosaka_config::output_names).unwrap_or_default(),
            same,
            missing: Vec::new(),
        }
    }

    /// Whether the monitor `name` is covered.
    pub(crate) fn includes(&self, name: &str) -> bool {
        self.wanted.is_none() || self.names.iter().any(|wanted| (self.same)(wanted, name))
    }

    /// The setting as written, for messages.
    #[cfg(target_os = "linux")]
    pub(crate) fn wanted(&self) -> &str {
        self.wanted.as_deref().unwrap_or("all")
    }

    /// The covered monitors among `all`, `name` naming each. Listed names with no monitor are warned about once,
    /// while the others are covered.
    ///
    /// # Errors
    /// No monitor is covered.
    pub(crate) fn choose<M>(&mut self, mut all: Vec<M>, name: impl Fn(&M) -> &str) -> Result<Vec<M>, String> {
        if !all.iter().any(|monitor| self.includes(name(monitor))) {
            let available: Vec<&str> = all.iter().map(&name).collect();
            return Err(match &self.wanted {
                Some(wanted) => {
                    format!("wallpaper.output {wanted:?} matches no monitor (available: {})", available.join(", "))
                }
                None => "no monitor found".to_owned(),
            });
        }
        let connected: Vec<&str> = all.iter().map(&name).collect();
        if let Some(line) = self.report(&connected) {
            openosaka_runtime::warning!("startup", "{line}");
        }
        all.retain(|monitor| self.includes(name(monitor)));
        Ok(all)
    }

    /// The warning for the listed names `connected` lacks, `None` when there are none or they were already said: a
    /// laptop undocked does not repeat itself at every rescan.
    fn report(&mut self, connected: &[&str]) -> Option<String> {
        let missing: Vec<String> = self
            .names
            .iter()
            .filter(|wanted| !connected.iter().any(|name| (self.same)(wanted, name)))
            .cloned()
            .collect();
        if self.missing == missing {
            return None;
        }
        let line = (!missing.is_empty()).then(|| {
            format!(
                "wallpaper.output lists {} with no monitor of that name; the others are covered",
                missing.join(", ")
            )
        });
        self.missing = missing;
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exact(wanted: &str, name: &str) -> bool {
        wanted == name
    }

    fn check(wanted: Option<&str>, expected: Result<&[&str], &str>) {
        let chosen = Selection::new(wanted, exact).choose(vec!["DP-1", "HDMI-A-1"], |name| name);
        match (chosen, expected) {
            (Ok(chosen), Ok(expected)) => assert_eq!(chosen, expected, "wanted {wanted:?}"),
            (Err(error), Err(expected)) => assert!(error.contains(expected), "wanted {wanted:?}: {error}"),
            (chosen, expected) => panic!("wanted {wanted:?}: got {chosen:?}, expected {expected:?}"),
        }
    }

    #[test]
    fn the_output_setting_picks_every_monitor_or_those_it_names() {
        check(None, Ok(&["DP-1", "HDMI-A-1"]));
        check(Some("HDMI-A-1"), Ok(&["HDMI-A-1"]));
        check(Some("HDMI-A-1, DP-1"), Ok(&["DP-1", "HDMI-A-1"]));
        check(Some("hdmi-a-1"), Err("available: DP-1, HDMI-A-1"));
        assert!(Selection::new(None, exact).choose(Vec::<&str>::new(), |name| name).is_err());
    }

    #[test]
    fn an_unplugged_output_in_a_list_is_said_once_until_the_missing_ones_change() {
        let mut selection = Selection::new(Some("DP-1,DP-9"), exact);
        let line = selection.report(&["DP-1"]).expect("a new missing output is said");
        assert!(line.contains("DP-9"), "{line}");
        assert_eq!(selection.report(&["DP-1"]), None, "not again at the next rescan");
        assert!(selection.report(&[]).is_some(), "a change is said");
        assert_eq!(selection.report(&["DP-1", "DP-9"]), None, "plugging them in is silent");
        assert!(selection.report(&["DP-1"]).is_some(), "and unplugging one again is said again");
    }
}
