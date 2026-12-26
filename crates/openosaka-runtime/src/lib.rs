//! Presentation-independent application logic shared by every frontend (`openosaka-app`, the optional
//! wallpaper plugin): project settings and the autonomous world with its pass thread.
//!
//! - [`background`]: telling the OS when the game is background work (a hidden window, the wallpaper): Linux timer
//!   slack and nice value, Windows EcoQoS, one narrow [`background::Background`] per thread.
//! - `build_info`: [`BuildInfo`], the commit, profile, target and features a binary was built with.
//! - [`power`]: what the system says about power (on battery, power saver) and the frame cap that follows from it.
//! - [`pacer`]: the schedule of a frame cap (a nominal time grid), one for the window and the wallpaper.
//! - [`persistence`]: profile store (session lock, last-good image, import/recover).
//! - [`saves`]: the named saves of the saves directory (list, create, copy, rename, delete, export, import).
//! - [`journal`]: the session journal (inputs and state digests of a play session, the crash hook).
//! - `world`: the autonomous world, re-exported below. Its modules:
//!   `canvas` (window/canvas sizes, clip mask, projection), `input` (`CameraPointer`),
//!   `autonomous` (`Autonomous`: simulation + scene pass, overlays, pose boundaries),
//!   `console` (`Console`: where the world's stdout lines go; the library never prints them),
//!   `diagnostics` (headless run, state line, frame digest, report), `error` (`WorldError`),
//!   `passes` (pass thread, game clock, snapshots), `physics` (the garments' secondary physics driver),
//!   `audio_setup` (`AudioSetup`), `build` (`WorldInput`/`WorldSpec`/`with_world`), `routine` (the modern routine checkpoint),
//!   `shared` (`Shared` mailbox, `Frame`, menu commands, wake events), `sound_events` (the simulation's sound cues),
//!   `spawn` (starting the pass thread) and `profile`; the smoothing layer `Autonomous` presents through is
//!   `transition`, `visual` and `lighting`.
//! - [`debug`]: the library entry points of the transition, dress and fit audits.
//!
//! All game data comes from an imported [`openosaka_content::ContentStore`]. Depends on `openosaka-content` (also the
//! native profile codec), `openosaka-core`, `openosaka-scene`, `openosaka-sim` and `openosaka-config`; `openosaka-audio`
//! only with the `audio` feature (default); `blake3`, `serde` and `serde_json` for the session journal. Must not depend on
//! `openosaka-import`, `openosaka-render` or any window, GPU or platform crate.
mod allocator;
pub mod background;
mod build_info;
pub mod debug;
pub mod diagnostics;
pub mod journal;
pub mod pacer;
pub mod persistence;
pub mod power;
pub mod saves;
mod world;

pub use allocator::limit_allocator_arenas;
pub use build_info::{BuildInfo, build_info};
#[cfg(all(feature = "audio", target_os = "linux"))]
pub use openosaka_audio::export_pulse_server;
pub use openosaka_sim::original::DAY_SECONDS;
pub use openosaka_sim::simulation::MAX_ROUTINE_IMAGE_SIZE;
#[cfg(feature = "audio")]
pub use world::AudioSetup;
pub use world::session;
pub use world::{
    Applied, Autonomous, CameraPointer, CanvasError, CanvasMove, ClipMask, CommandQueueError, Console, FinishOnUnwind,
    Frame, Interaction, MAX_BLEND_TICKS, MenuCommand, MenuValues, PASS_THREAD, PreviousFrame, ProfileError, Reloaded,
    Shared, Wake, WorldError, WorldInput, WorldSpec, clip_mask, end_passes, headless, install_profile_image,
    modern_passes, report, snapshot, spawn_passes, window_size, window_size_for, with_world, with_world_recovering,
};

/// The sound output devices a player can choose from (`audio.device`), the system's default marked.
#[cfg(feature = "audio")]
pub use openosaka_audio::{OutputDevice, output_devices};

/// Opens the audio output the way playback does, without printing, and returns the `system / device` name that works
/// (`openosaka doctor`). The error lists every attempt that failed.
#[cfg(feature = "audio")]
pub fn probe_audio() -> Result<String, openosaka_audio::ProbeError> {
    openosaka_audio::probe_output()
}
