//! Presentation-independent application logic shared by every frontend (`openosaka-app`, the optional
//! wallpaper plugin): project settings and the autonomous world with its pass thread.
//!
//! - [`background`]: telling the OS when the game is background work (a hidden window, the wallpaper): Linux timer
//!   slack and nice value, Windows EcoQoS, one narrow [`background::Background`] per thread.
//! - [`power`]: what the system says about power (on battery, power saver) and the frame cap that follows from it.
//! - [`pacer`]: the schedule of a frame cap (a nominal time grid), one for the window and the wallpaper.
//! - [`persistence`]: profile store (session lock, last-good image, import/recover).
//! - [`journal`]: the session journal (inputs and state digests of a play session, the crash hook).
//! - `world`: the autonomous world, re-exported below. Its modules:
//!   `canvas` (window/canvas sizes, clip mask, projection), `input` (`CameraPointer`),
//!   `autonomous` (`Autonomous`: simulation + scene pass, overlays, pose boundaries),
//!   `console` (`Console`: where the world's stdout lines go; the library never prints them),
//!   `diagnostics` (headless run, state line, frame digest, report),
//!   `passes` (pass thread, game clock, snapshots), `build` (`WorldInput`/`WorldSpec`/`with_world`),
//!   `shared` (`Shared` mailbox, `Frame`, menu commands, wake events), `presentation` (the one interface of the presentation layer
//!   `Autonomous` speaks to) and `profile`; the smoothing layer behind it is `transition`, `visual` and `lighting`.
//!   `audit` is the public face of the transition and dress audits that live in `world`.
//!
//! All game data comes from an imported [`openosaka_content::ContentStore`]. Depends on `openosaka-content` (also the
//! native profile codec), `openosaka-core`, `openosaka-scene`, `openosaka-sim` and `openosaka-config`; `openosaka-audio`
//! only with the `audio` feature (default); `blake3`, `serde` and `serde_json` for the session journal. Must not depend on
//! `openosaka-import`, `openosaka-render` or any window, GPU or platform crate.
pub mod background;
mod build_info;
pub mod journal;
pub mod pacer;
pub mod persistence;
pub mod power;
mod world;

/// The transition and dress audits as library entry points (`openosaka debug audit`): option structs, entry functions and
/// the report files they return.
pub mod audit {
    pub use crate::world::audit::{
        AuditError, AuditOutput, DressAuditOptions, TransitionAuditOptions, dress_audit, transition_audit,
    };
}

pub use build_info::{BuildInfo, build_info};
#[cfg(all(feature = "audio", target_os = "linux"))]
pub use openosaka_audio::export_pulse_server;
#[cfg(feature = "audio")]
pub use world::AudioSetup;
pub use world::session;
pub use world::{
    Autonomous, CameraPointer, CanvasError, ClipMask, CommandQueueError, Console, FinishOnUnwind, Frame, Interaction,
    MenuCommand, MenuValues, PASS_THREAD, ProfileError, Shared, Wake, WorldError, WorldInput, WorldSpec, clip_mask,
    end_passes, headless, install_profile_image, modern_passes, report, snapshot, window_size, window_size_for,
    with_world,
};
pub use world::{MAX_BLEND_TICKS, PreviousFrame};
/// Opens the audio output the way playback does, without printing, and returns the `system / device` name that works
/// (`openosaka doctor`). The error lists every attempt that failed.
#[cfg(feature = "audio")]
pub fn probe_audio() -> Result<String, openosaka_audio::ProbeError> {
    openosaka_audio::probe_output()
}
