//! The shipped defaults of the settings (the values of the original's `tsu_han.cfg` where it had one) and the in-game
//! menu's mapping of a window mode onto settings keys.

/// Defaults of the settings that replace the original's `tsu_han.cfg`: the values of the distributed game's
/// `tsu_han.cfg` (`WindowConfig` 2, `TopmostMode` 0, `FixMode` 0, `SoundMode` 1, `CameraMode` 1, `HirahiraMode` 1),
/// what a run on the original corpus read before the content cutover. CONFIRMED by the shipped file's bytes;
/// `openosaka import` converts a game's own file into explicit keys.
pub const DEFAULT_WINDOW_CONFIG: u8 = RESOLUTION_BIG;
/// The shipped default of `topmost`.
pub const DEFAULT_TOPMOST: bool = false;
/// The shipped default of `fix_position`.
pub const DEFAULT_FIX_POSITION: bool = false;
/// The shipped default of `audio`.
pub const DEFAULT_AUDIO: bool = true;
/// Shipped `audio.mute_when_hidden`: a game nobody sees is silent, so the processor can sleep through it. Not part of
/// the original (which has no hidden state); a modern setting.
pub(crate) const DEFAULT_MUTE_WHEN_HIDDEN: bool = true;
/// The shipped default of `camera_auto`.
pub const DEFAULT_CAMERA_AUTO: bool = true;
/// The shipped default of `hirahira`.
pub const DEFAULT_HIRAHIRA: bool = true;

/// Shipped `resolution` codes (the original's `WindowConfig`): canvas 640x480 / 800x600 / 1280x1024.
pub(crate) const RESOLUTION_SMALL: u8 = 0;
pub(crate) const RESOLUTION_MEDIUM: u8 = 1;
pub(crate) const RESOLUTION_BIG: u8 = 2;
/// Shipped `WindowMode` codes: clipped speech-bubble window and borderless fullscreen.
const WINDOW_MODE_CLIPPED: u8 = 0;
const WINDOW_MODE_BORDERLESS: u8 = 2;
/// Height of the logical 2D viewport for `ui_scale=proportional`.
pub const LOGICAL_VIEWPORT_HEIGHT: u32 = 480;
/// Speed multipliers are stored in thousandths: `1000` is the original rate.
pub(crate) const SPEED_SCALE: u32 = 1000;
/// Shipped `controls.speed_key`.
pub(crate) const DEFAULT_SPEED_KEY: &str = "F9";
/// Shipped `window.startup_hud_ms`.
pub(crate) const DEFAULT_STARTUP_HUD_MS: u32 = 5000;
/// Shipped `autobuy_windup`, in milliseconds.
pub(crate) const DEFAULT_AUTOBUY_WINDUP_MS: u32 = 3000;
/// Shipped `display.fps`.
pub(crate) const DEFAULT_MAX_FPS: u32 = 60;
/// Thousandths in a scale of `1.0`: `display.render_scale` is stored in them, as the game speed is.
pub const RENDER_SCALE_UNIT: u32 = 1000;
/// Lowest `display.render_scale`, in thousandths: a quarter of the size in each direction, the 3D view at one sixteenth
/// of the pixels. Below that the upscaled image is too coarse to be a picture of the room, and a typo such as `0.025`
/// is refused instead of drawing a few dozen pixels.
pub(crate) const MIN_RENDER_SCALE_MILLI: u32 = 250;
/// Shipped `wallpaper.share_scene`: every output draws the scene at its own size, as it always has. A modern setting,
/// not part of the original.
pub(crate) const DEFAULT_SHARE_SCENE: bool = false;
/// Shipped `display.battery_fps`: while the computer runs on battery or in the power-saving mode the game presents at
/// most this many frames per second, half the shipped `display.max_fps`. The simulation keeps its own rate and the
/// modern interpolation keeps the motion smooth, so what changes is how often a frame is drawn: the cost a battery
/// pays most for. A modern setting, not part of the original.
pub(crate) const DEFAULT_BATTERY_FPS: u32 = 30;
/// Shipped `wallpaper.wallpaper_fps`.
pub(crate) const DEFAULT_WALLPAPER_FPS: u32 = 60;
/// Shipped `wallpaper.idle_pause_s`, in seconds.
pub(crate) const DEFAULT_WALLPAPER_IDLE_PAUSE_S: u32 = 300;
/// Shipped `wallpaper.pause_on_battery`, `wallpaper.pause_on_power_saver` and `wallpaper.pause_on_fullscreen`: a
/// wallpaper nobody can see, or that costs energy the user is saving, stops drawing. The Windows wallpaper already
/// paused on battery saver, energy saver and a full-screen application before they were settings. Not part of the
/// original; modern settings.
pub(crate) const DEFAULT_WALLPAPER_PAUSE: bool = true;
/// Highest `volume` percent, also the shipped volume.
pub(crate) const MAX_VOLUME: u8 = 100;
/// Highest function key `F<n>`.
pub(crate) const MAX_FUNCTION_KEY: u8 = 12;
/// Shipped `controls.report_key`: marks a bug moment in the session journal.
pub(crate) const DEFAULT_REPORT_KEY: &str = "F12";
/// Shipped `debug.journal`: every play session is recorded.
pub(crate) const DEFAULT_JOURNAL: bool = true;
/// Shipped `debug.journal_keep`: the number of recent session journals kept.
pub(crate) const DEFAULT_JOURNAL_KEEP: u32 = 10;

/// Settings-file pairs of a `WindowMode` (0 = clipped window, 1 = plain window, 2 = borderless fullscreen): the
/// mapping of the in-game menu's `Shape` row, shared with `openosaka import`.
pub fn window_mode_pairs(mode: u8) -> [(&'static str, &'static str); 2] {
    [
        ("display.fullscreen", if mode == WINDOW_MODE_BORDERLESS { "borderless" } else { "windowed" }),
        ("window.clip", if mode == WINDOW_MODE_CLIPPED { "on" } else { "off" }),
    ]
}
