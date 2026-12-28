//! The shipped defaults of the settings (the original's own `tsu_han.cfg` defaults where it has one, unless a default
//! says it is modern) and the in-game menu's mapping of a window mode onto settings keys.

use crate::{Binding, BoundKey, MouseButton};

/// OpenOsaka uses the big canvas as a modern default. The original starts with a 640×480 canvas in a 640×640 clipped
/// window (`WindowConfig` 0, `WindowMode` 0). Source: `0045a130`.
pub const DEFAULT_WINDOW_CONFIG: u8 = RESOLUTION_BIG;
/// The shipped default of `topmost`, the original's (`TopmostMode` 0). Source: `0045a130`.
pub const DEFAULT_TOPMOST: bool = false;
/// The shipped default of `fix_position`, the original's (`FixMode` 0). Source: `0045a130`.
pub const DEFAULT_FIX_POSITION: bool = false;
/// The shipped default of `audio`, the original's (`SoundMode` 1). Source: `0045a130`.
pub const DEFAULT_AUDIO: bool = true;
/// Shipped `audio.mute_when_hidden`: a game nobody sees is silent, so the processor can sleep through it. Not part of
/// the original (which has no hidden state); a modern setting.
pub(crate) const DEFAULT_MUTE_WHEN_HIDDEN: bool = true;
/// The shipped default of `camera_auto`, the original's (`CameraMode` 1). Source: `0045a130`.
pub const DEFAULT_CAMERA_AUTO: bool = true;
/// The shipped default of `hirahira`, the original's (`HirahiraMode` 1). Source: `0045a130`.
pub const DEFAULT_HIRAHIRA: bool = true;

/// Shipped `resolution` codes (the original's `WindowConfig`): canvas 640x480 / 800x600 / 1280x1024.
pub(crate) const RESOLUTION_SMALL: u8 = 0;
pub(crate) const RESOLUTION_MEDIUM: u8 = 1;
pub(crate) const RESOLUTION_BIG: u8 = 2;
/// Height of the logical 2D viewport for `ui_scale=proportional`.
pub const LOGICAL_VIEWPORT_HEIGHT: u32 = 480;
/// [`LOGICAL_VIEWPORT_HEIGHT`] of the square `Window&Clip` canvases: the middle one, whose TV place the original made for
/// the speech-bubble mask. There the TV takes two fifths of the width and leaves most of the room in view.
pub(crate) const LOGICAL_CLIP_VIEWPORT_HEIGHT: u32 = 800;
/// Thousandths in `1.0`: speeds, render scales and mip biases are stored in them, so `1000` is the original rate.
pub const MILLI: u32 = 1000;
/// Shipped `controls.exit_key`: the window closes, saving, on Escape.
pub(crate) const DEFAULT_EXIT_KEY: Binding = Binding::key(BoundKey::Escape);
/// Shipped `controls.menu_key`: the right button opens the in-game menu.
pub(crate) const DEFAULT_MENU_KEY: Binding = Binding::button(MouseButton::Right);
/// Shipped `controls.camera_key`: the left button turns the camera (and, in the window's move area, moves the window).
pub(crate) const DEFAULT_CAMERA_KEY: Binding = Binding::button(MouseButton::Left);
/// Shipped `controls.shop_key`: the left button buys the TV shop offer under the cursor.
pub(crate) const DEFAULT_SHOP_KEY: Binding = Binding::button(MouseButton::Left);
/// Shipped `controls.zoom_key`: the wheel zooms the camera.
pub(crate) const DEFAULT_ZOOM_KEY: Binding = Binding::wheel();
/// Shipped `controls.shift_key`: holding Shift is the camera's shift state.
pub(crate) const DEFAULT_SHIFT_KEY: Binding = Binding::key(BoundKey::Shift);
/// Shipped `controls.speed_key`.
pub(crate) const DEFAULT_SPEED_KEY: Binding = Binding::key(BoundKey::F9);
/// Shipped `game.speed_presets`, in thousandths: the speeds that the speed key cycles through.
pub(crate) const DEFAULT_SPEED_PRESETS_MILLI: [u32; 5] = [500, 1000, 5000, 10_000, 20_000];
/// Shipped `window.startup_hud_ms`: long enough to see the startup window without holding the game back. The `original`
/// preset restores the original's 5000 ms. Source: the original's `00458a40(0x1388)` call.
pub(crate) const DEFAULT_STARTUP_HUD_MS: u32 = 1500;
/// Shipped `interface.menu_dim`: how much of the room the OpenOsaka menu darkens behind it, in percent. Enough to separate
/// the panel from the room, little enough to keep the room readable.
pub(crate) const DEFAULT_MENU_DIM_PERCENT: u8 = 35;
/// Highest `interface.menu_dim`, in percent: a scrim that dark hides the room it was meant to leave visible.
pub(crate) const MAX_MENU_DIM_PERCENT: u8 = 60;
/// Lowest `interface.text_size`, in percent: smaller than this the menu's 10 px captions are no longer legible, even
/// on a large window.
pub(crate) const MIN_TEXT_SIZE_PERCENT: u8 = 55;
/// Highest `interface.text_size`, in percent: larger than this the rows of the two-page spread no longer fit.
pub(crate) const MAX_TEXT_SIZE_PERCENT: u8 = 130;
/// Shipped `interface.text_size`, in percent: the sizes the menu was designed at.
pub(crate) const DEFAULT_TEXT_SIZE_PERCENT: u8 = 100;
/// Shipped `game.autobuy_windup_ms`: how long the offer stays open before autobuy clicks.
pub(crate) const DEFAULT_AUTOBUY_WINDUP_MS: u32 = 5000;
/// Shipped `frame.max_fps`.
pub(crate) const DEFAULT_MAX_FPS: u32 = 60;
/// Shipped `frame.latency`: the frames the GPU may queue ahead of the display, 1 for the lowest input-to-screen latency.
/// Source: `desired_maximum_frame_latency` in the renderer's surface configuration.
pub const DEFAULT_FRAME_LATENCY: u8 = 1;
/// Highest `frame.latency`: triple buffering, past which the queue only adds input latency.
pub(crate) const MAX_FRAME_LATENCY: u8 = 3;
/// Highest `graphics.anisotropy`, and its default: the largest level wgpu accepts (`SamplerDescriptor::anisotropy_clamp`
/// is 1 to 16). The level only applies with `graphics.mipmaps`, so the shipped frames do not change.
pub(crate) const MAX_ANISOTROPY: u8 = 16;
/// Shipped `graphics.mipmap_bias`, in thousandths: one level sharper than the sampler's choice.
/// Source: captures of the shipped content at the big canvas against its level-0 frames.
pub(crate) const DEFAULT_MIPMAP_BIAS_MILLI: i32 = -1000;
/// Lowest and highest `graphics.mipmap_bias`, in thousandths: two levels either way, past which the textures are
/// either mosaic or mush.
pub(crate) const MIN_MIPMAP_BIAS_MILLI: i32 = -2000;
pub(crate) const MAX_MIPMAP_BIAS_MILLI: i32 = 2000;
/// The `graphics.render_scale` of `1.0`: every pixel of the rectangle the 3D view is shown in.
pub const RENDER_SCALE_UNIT: u32 = MILLI;
/// Lowest `graphics.render_scale`, in thousandths: a quarter of the size in each direction, the 3D view at one sixteenth
/// of the pixels. Below that the upscaled image is too coarse to be a picture of the room, and a typo such as `0.025`
/// is refused instead of drawing a few dozen pixels.
pub(crate) const MIN_RENDER_SCALE_MILLI: u32 = 250;
/// Highest `graphics.render_scale`, in thousandths: twice the size in each direction, four times the pixels, past which
/// the GPU cost grows faster than the visible gain and a typo such as `20` is refused instead of exhausting the GPU's
/// memory. Source: the present pass's area filter, which averages 2 by 2 source texels per pixel at exactly this ratio.
pub const MAX_RENDER_SCALE_MILLI: u32 = 2000;
/// Neutral 3D and UI brightness in percent: colours are shown without adjustment.
pub const DEFAULT_BRIGHTNESS_PERCENT: u16 = 100;
/// Highest 3D or UI brightness: twice the RGB intensity.
pub(crate) const MAX_BRIGHTNESS_PERCENT: u8 = 200;
/// Neutral `graphics.sharpen`: the 3D view is not sharpened. Source: the shipped frames, which the original draws unfiltered.
pub const DEFAULT_SHARPEN_PERCENT: u8 = 0;
/// Highest `graphics.sharpen` in percent: full strength of the present pass's contrast-adaptive sharpening.
pub const MAX_SHARPEN_PERCENT: u8 = 100;
/// Neutral `color.gamma` in thousandths (`1.0`): the output is the colour the content draws.
pub const DEFAULT_GAMMA_MILLI: u16 = 1000;
/// Lowest and highest `color.gamma`, in thousandths: past them the picture is either black or white but for a few levels.
pub(crate) const MIN_GAMMA_MILLI: u32 = 200;
pub(crate) const MAX_GAMMA_MILLI: u32 = 3000;
/// Neutral `color.contrast` in percent: colours keep their distance from mid grey.
pub const DEFAULT_CONTRAST_PERCENT: u16 = 100;
/// Neutral `color.saturation` in percent: colours keep their distance from their luma.
pub const DEFAULT_SATURATION_PERCENT: u16 = 100;
/// Highest `color.contrast` and `color.saturation`: twice the shipped distance from mid grey or from the luma.
pub(crate) const MAX_GRADE_PERCENT: u8 = 200;
/// Shipped `frame.battery_fps`: a presentation cap that reduces power consumption when power saving is active.
pub(crate) const DEFAULT_BATTERY_FPS: u32 = 30;
/// Shipped `wallpaper.idle_pause_s`, in seconds.
pub(crate) const DEFAULT_WALLPAPER_IDLE_PAUSE_S: u32 = 300;
/// Highest `audio.volume`, in percent.
pub(crate) const MAX_VOLUME: u8 = 100;
/// Shipped `audio.volume`, in percent: half, so that the first start is not loud.
pub(crate) const DEFAULT_VOLUME: u8 = 50;
/// Shipped `controls.back_key`: goes back in the in-game menu, as Escape does everywhere else.
pub(crate) const DEFAULT_BACK_KEY: Binding = Binding::key(BoundKey::Escape);
/// Shipped `controls.peek_key`: held, the in-game menu fades so that the room shows through.
pub(crate) const DEFAULT_PEEK_KEY: Binding = Binding::key(BoundKey::P);
/// Shipped `controls.search_key`: moves the in-game menu's focus to the search field.
pub(crate) const DEFAULT_SEARCH_KEY: Binding = Binding::key(BoundKey::Slash);
/// Shipped `controls.report_key`: marks a bug moment in the session journal.
pub(crate) const DEFAULT_REPORT_KEY: Binding = Binding::key(BoundKey::F12);
/// Shipped `debug.journal`: every play session is recorded.
pub(crate) const DEFAULT_JOURNAL: bool = true;
/// Shipped `debug.journal_keep`: the number of recent session journals kept.
pub(crate) const DEFAULT_JOURNAL_KEEP: u32 = 10;
/// Caps retained journals to avoid unbounded disk usage.
pub(crate) const MAX_JOURNAL_KEEP: u32 = 1000;

/// The original window presentation selected by the in-game menu. Source: `0045a130`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowMode {
    /// A clipped speech-bubble window.
    Clipped,
    /// A plain window.
    Plain,
    /// A borderless fullscreen window.
    Borderless,
}

/// A `WindowMode` code outside the original's three choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidWindowMode(pub u8);

impl std::fmt::Display for InvalidWindowMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unknown window mode {}", self.0)
    }
}

impl std::error::Error for InvalidWindowMode {}

impl TryFrom<u8> for WindowMode {
    type Error = InvalidWindowMode;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Clipped),
            1 => Ok(Self::Plain),
            2 => Ok(Self::Borderless),
            _ => Err(InvalidWindowMode(value)),
        }
    }
}

impl WindowMode {
    /// Settings-file values for the original menu's `Shape` row.
    pub const fn pairs(self) -> [(&'static str, &'static str); 2] {
        [
            ("window.fullscreen", if matches!(self, Self::Borderless) { "borderless" } else { "windowed" }),
            ("window.clip", if matches!(self, Self::Clipped) { "on" } else { "off" }),
        ]
    }
}
