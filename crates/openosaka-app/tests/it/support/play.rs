//! `openosaka play` in the isolated environment.
use std::{path::Path, process::Command};

/// The isolated environment (exclusive: every test that spawns the binary here may also lock a profile in its own
/// process) with a settings file that turns the modern presentation off.
pub(crate) struct Scratch(pub(crate) super::Scratch);

impl Scratch {
    /// `resolution` is the run's `WindowConfig` setting (the qualified runs' `tsu_han.cfg` value).
    pub(crate) fn new(name: &str, resolution: Option<&str>) -> Self {
        let scratch = super::Scratch::exclusive(name).unwrap();
        let config = scratch.join("config/openosaka");
        std::fs::create_dir_all(&config).unwrap();
        let resolution = resolution.map_or(String::new(), |value| format!("resolution = \"{value}\"\n"));
        std::fs::write(
            config.join("settings.toml"),
            format!(
                "[modern]\nsmooth_transitions = false\nsmooth_lighting = false\nsmooth_camera = false\nsecondary_physics = false\n[display]\nui_scale = \"original\"\n{resolution}"
            ),
        )
        .unwrap();
        Self(scratch)
    }
}

/// `openosaka play --content <content>` with the isolated environment; callers add the run arguments.
pub(crate) fn simulate_in(scratch: &Scratch, content: &Path) -> Command {
    let mut command = scratch.0.command();
    command.arg("play").arg("--content").arg(content);
    command
}
