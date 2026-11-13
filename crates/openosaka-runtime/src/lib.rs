//! Presentation-independent application logic shared by every frontend (`openosaka-app`, the optional
//! wallpaper plugin): project settings and the autonomous world with its pass thread.
//!
//! - [`persistence`]: profile store (session lock, last-good image, import/recover).
//! - [`journal`]: the session journal (inputs and state digests of a play session, the crash hook).
//! - `world`: the autonomous world, re-exported below. Its modules:
//!   `canvas` (window/canvas sizes, clip mask, projection), `input` (`CameraPointer`),
//!   `autonomous` (`Autonomous`: simulation + scene pass, overlays, pose boundaries),
//!   `diagnostics` (headless run, state line, frame digest, report),
//!   `passes` (pass thread, game clock, snapshots), `build` (`WorldInput`/`WorldSpec`/`with_world`),
//!   `shared` (`Shared` mailbox, `Frame`, menu commands, wake events), `presentation` (the one interface of the presentation layer
//!   `Autonomous` speaks to) and `profile`; the smoothing layer behind it is `transition`, `visual`, `lighting` (feature
//!   `modern-visuals`), its identity form `identity` (without). `audit` (feature `audit`) is the public face of the
//!   transition and dress audits that live in `world`.
//!
//! All game data comes from an imported [`openosaka_content::ContentStore`]. Depends on `openosaka-content`, `openosaka-core`,
//! `openosaka-scene`, `openosaka-sim`, `openosaka-config` and, for saves only, `openosaka-formats`; `openosaka-audio` only with the
//! `audio` feature (default); `blake3`, `serde` and `serde_json` for the session journal. Must not depend on
//! `openosaka-import`, `openosaka-render` or any window, GPU or platform crate.
mod build_info;
pub mod journal;
pub mod persistence;
mod world;

/// The transition and dress audits as library entry points (`openosaka debug audit`): option structs, entry functions and
/// the report files they return. The dress audit also needs `modern-physics`; both need `modern-visuals`.
#[cfg(feature = "audit")]
#[cfg(feature = "modern-visuals")]
pub mod audit {
    pub use crate::world::audit::{AuditOutput, TransitionAuditOptions, transition_audit};
    #[cfg(feature = "modern-physics")]
    pub use crate::world::audit::{DressAuditOptions, dress_audit};
}

pub use build_info::{BuildInfo, build_info};
#[cfg(all(feature = "audio", target_os = "linux"))]
pub use openosaka_audio::export_pulse_server;
#[cfg(feature = "audio")]
pub use world::AudioSetup;
pub use world::session;
pub use world::{
    Autonomous, CameraPointer, ClipMask, FinishOnUnwind, Frame, Interaction, MenuCommand, MenuValues, Shared, Wake,
    WorldInput, WorldSpec, clip_mask, end_passes, headless, install_profile_image, modern_passes, report, snapshot,
    window_size, window_size_for, with_world,
};
#[cfg(feature = "modern-visuals")]
pub use world::{MAX_BLEND_TICKS, PreviousFrame};
/// Opens the audio output the way playback does, without printing, and returns the `system / device` name that works
/// (`openosaka doctor`). The error lists every attempt that failed.
#[cfg(feature = "audio")]
pub fn probe_audio() -> Result<String, String> {
    openosaka_audio::probe_output()
}

/// The warning line for each modern key in `modern_on` whose feature this build left out.
fn compiled_out_lines(modern_on: &[&str]) -> Vec<String> {
    modern_on
        .iter()
        .filter_map(|&key| {
            let (feature, built) = match key {
                "modern.secondary_physics" => ("modern-physics", cfg!(feature = "modern-physics")),
                _ => ("modern-visuals", cfg!(feature = "modern-visuals")),
            };
            (!built).then(|| {
                format!("warning: {key} = true is unavailable: this build has no `{feature}` feature; it stays off")
            })
        })
        .collect()
}

/// Reports each modern key the settings turned on (`Settings::modern_on`) whose feature this build left out
/// (`modern-physics`, `modern-visuals`); the run goes on without it. Unset keys are never reported. Prints each
/// line to stderr and returns them (the session journal's header keeps them).
pub fn warn_compiled_out(settings: &openosaka_config::Settings) -> Vec<String> {
    let lines = compiled_out_lines(&settings.modern_on);
    for line in &lines {
        eprintln!("{line}");
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::compiled_out_lines;

    const PHYSICS: [&str; 1] = ["modern.secondary_physics"];
    const VISUALS: [&str; 3] = ["modern.smooth_transitions", "modern.smooth_lighting", "modern.interpolation"];

    #[test]
    fn keys_that_were_not_turned_on_are_never_reported() {
        assert!(compiled_out_lines(&[]).is_empty());
    }

    #[test]
    #[cfg(not(feature = "modern-physics"))]
    fn physics_keys_are_reported_without_the_modern_physics_feature() {
        let lines = compiled_out_lines(&PHYSICS);
        assert_eq!(lines.len(), PHYSICS.len());
        for (line, key) in lines.iter().zip(PHYSICS) {
            assert_eq!(
                line,
                &format!(
                    "warning: {key} = true is unavailable: this build has no `modern-physics` feature; it stays off"
                )
            );
        }
    }

    #[test]
    #[cfg(feature = "modern-physics")]
    fn physics_keys_are_not_reported_with_the_modern_physics_feature() {
        assert!(compiled_out_lines(&PHYSICS).is_empty());
    }

    #[test]
    #[cfg(not(feature = "modern-visuals"))]
    fn visual_keys_are_reported_without_the_modern_visuals_feature() {
        let lines = compiled_out_lines(&VISUALS);
        assert_eq!(lines.len(), VISUALS.len());
        assert!(lines.iter().all(|line| line.contains("no `modern-visuals` feature; it stays off")), "{lines:?}");
    }

    #[test]
    #[cfg(feature = "modern-visuals")]
    fn visual_keys_are_not_reported_with_the_modern_visuals_feature() {
        assert!(compiled_out_lines(&VISUALS).is_empty());
    }
}
