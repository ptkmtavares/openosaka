//! The enums every frontend shares: frame pacing, UI scale, the startup presentation options, window placement, the
//! renderer backend, how the canvas fits a surface and which frontend runs.

use crate::defaults::{LOGICAL_CLIP_VIEWPORT_HEIGHT, LOGICAL_VIEWPORT_HEIGHT};

/// Pacing modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pacing {
    /// The game runs at its own fixed rate (times `game.speed`), independent of presentation.
    Modern,
    /// The game is bound to the frame rate: no internal limiter, each pass runs one callback and waits for the
    /// previous pass's frame to be presented, so game speed follows the display's refresh rate / `frame.max_fps`.
    Original,
}

/// How pointer motion controls camera orbit sensitivity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraSensitivity {
    /// Scale pointer motion relative to the surface size.
    Relative,
    /// Use the original raw pointer-motion behavior.
    Original,
}

/// How the 2D interface (shop, ending credits, menu) is laid out on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiScale {
    /// Logical UI viewport of height 480 (800 for a clipped window) with the canvas aspect: the same panel/TV physical size
    /// at every `WindowConfig` for the same canvas height (a deliberate modern-presentation choice; the 3D viewport and
    /// camera are untouched).
    Proportional,
    /// The original: the UI is laid out in the actual canvas pixels (`tsu_han.cfg` WindowConfig sizes).
    Original,
}

/// Startup-only presentation choices; original fixtures explicitly opt out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualOptions {
    /// Smooth screen transitions.
    pub smooth_transitions: bool,
    /// Smooth lighting.
    pub smooth_lighting: bool,
    /// The view glides for a moment to where a drag or a zoom puts the camera; never changes the camera saved.
    pub smooth_camera: bool,
    /// UI scale of the presentation.
    pub ui_scale: UiScale,
    /// The modern secondary motion: one solver with weight, air drag and inertia for the hair and the dress, over the
    /// analytic body and room volumes; never changes gameplay state.
    pub secondary_physics: bool,
}

impl VisualOptions {
    /// The original presentation: every option off and the original UI scale.
    pub const fn original() -> Self {
        Self {
            smooth_transitions: false,
            smooth_lighting: false,
            smooth_camera: false,
            ui_scale: UiScale::Original,
            secondary_physics: false,
        }
    }

    /// Logical viewport the 2D interface (shop roots/overlay/clicks, ending credits, menu) is laid out in for an
    /// actual `canvas`. `Original`: the canvas itself. `Proportional`: height 480 and the canvas aspect, rounded
    /// (640x480 and 800x600 -> 640x480, 1280x1024 -> 600x480), or 800x800 for a square canvas, which only a clipped
    /// window has. Simulation window size, 3D projection and camera always use the real canvas. A pointer maps canvas -> UI
    /// by `ui / canvas` of the fractional canvas coordinate.
    pub const fn ui_viewport(&self, canvas: (u32, u32)) -> (u32, u32) {
        match self.ui_scale {
            UiScale::Original => canvas,
            UiScale::Proportional if canvas.1 == 0 => canvas,
            UiScale::Proportional if canvas.0 == canvas.1 => {
                (LOGICAL_CLIP_VIEWPORT_HEIGHT, LOGICAL_CLIP_VIEWPORT_HEIGHT)
            }
            UiScale::Proportional => {
                let width = (canvas.0 as u64 * LOGICAL_VIEWPORT_HEIGHT as u64 + canvas.1 as u64 / 2) / canvas.1 as u64;
                (if width > u32::MAX as u64 { u32::MAX } else { width as u32 }, LOGICAL_VIEWPORT_HEIGHT)
            }
        }
    }
}

impl Default for VisualOptions {
    fn default() -> Self {
        Self {
            smooth_transitions: true,
            smooth_lighting: true,
            smooth_camera: true,
            ui_scale: UiScale::Proportional,
            secondary_physics: true,
        }
    }
}

/// Window placement on the display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fullscreen {
    /// A normal window on the desktop.
    Windowed,
    /// A window covering the display, without decorations.
    Borderless,
}

/// Renderer backend preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// Best available backend: Vulkan, then OpenGL; on Windows Vulkan, Direct3D 12, OpenGL, then Direct3D 12's
    /// software adapter (WARP).
    Auto,
    /// Vulkan.
    Vulkan,
    /// Direct3D 12, with WARP as its software adapter. Windows only; elsewhere it is an unavailable backend.
    Dx12,
    /// OpenGL.
    OpenGl,
}

impl Backend {
    /// The `graphics.backend` text of the choice.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Vulkan => "vulkan",
            Self::Dx12 => "dx12",
            Self::OpenGl => "opengl",
        }
    }
}

/// Whether the renderer may keep scene textures compressed on the GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureCompression {
    /// BC7 for the textures that can be, on an adapter that supports it and is not a software rasterizer; RGBA8 otherwise.
    Auto,
    /// RGBA8 everywhere, the pixels the content decodes to.
    Off,
}

/// How many samples per pixel the 3D view is drawn with (`graphics.antialiasing`): multisample anti-aliasing smooths the
/// edges of the geometry, not the detail inside a texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Antialiasing {
    /// One sample per pixel: the shipped frames byte for byte.
    Off,
    /// Two samples per pixel.
    Msaa2,
    /// Four samples per pixel.
    Msaa4,
    /// Eight samples per pixel.
    Msaa8,
}

impl Antialiasing {
    /// The samples per pixel this level asks for.
    pub const fn samples(self) -> u8 {
        match self {
            Self::Off => 1,
            Self::Msaa2 => 2,
            Self::Msaa4 => 4,
            Self::Msaa8 => 8,
        }
    }
}

/// Post-process anti-aliasing of the 3D view (`graphics.post_aa`): FXAA in the present pass, SMAA in passes of its own
/// before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostAa {
    /// No post-process: the shipped frames byte for byte.
    Off,
    /// FXAA 3.11: blends the edges whose local luma contrast is high, along the edge.
    Fxaa,
    /// SMAA 1x (quality preset High): finds the edges in the finished picture, estimates the shape of each one and
    /// blends each pixel with its neighbour by the area the edge covers.
    Smaa,
}

/// How a presented frame reaches the display (`frame.present_mode`). A surface that lacks a mode gets the nearest one
/// below it: immediate, mailbox, fifo. Under original pacing the frame rate is the game speed, hence the `original`
/// preset avoids the modes that wait for the display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentMode {
    /// Waits for the vertical blank: no tearing. Every surface supports it.
    Fifo,
    /// Like [`PresentMode::Fifo`], but a frame that misses the blank is shown at once and may tear.
    FifoRelaxed,
    /// No tearing; the newest frame replaces the one waiting for the blank (low latency).
    Mailbox,
    /// Never waits: may tear.
    Immediate,
}

impl PresentMode {
    /// The settings-file text of the mode.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fifo => "fifo",
            Self::FifoRelaxed => "fifo-relaxed",
            Self::Mailbox => "mailbox",
            Self::Immediate => "immediate",
        }
    }
}

/// How the present pass stretches the 3D view when it is not drawn at the size it is shown at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpscaleFilter {
    /// Bilinear interpolation of the four nearest texels.
    Linear,
    /// Texel replication: every drawn pixel becomes a block of one colour.
    Nearest,
    /// Catmull-Rom bicubic interpolation (B = 0, C = 0.5), sharper than `Linear`.
    Bicubic,
}

/// How the canvas fills a surface of another aspect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// Preserve the canvas aspect, with black bars where needed.
    Letterbox,
    /// Widen the 3D view on wider surfaces; keep bars on taller ones.
    /// Overlays stay centred at the canvas aspect.
    ExpandHorizontal,
    /// Extend the 3D view vertically on taller surfaces; keep bars on wider ones.
    /// Overlays stay centred at the canvas aspect.
    ExpandVertical,
    /// Extend the 3D view on either axis to fill the surface without distortion.
    /// Overlays stay centred at the canvas aspect.
    ExpandBoth,
}

impl Fit {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Letterbox => "letterbox",
            Self::ExpandHorizontal => "expand-horizontal",
            Self::ExpandVertical => "expand-vertical",
            Self::ExpandBoth => "expand-both",
        }
    }
}

/// Frontend that runs the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Ordinary windowed frontend (`openosaka-app`).
    Window,
    /// The desktop wallpaper (`openosaka-wallpaper`).
    Wallpaper,
}
impl Mode {
    /// Both frontends, in the order the file lists their tables.
    pub const ALL: [Mode; 2] = [Mode::Window, Mode::Wallpaper];

    /// The name of the frontend: the table of the settings file that overrides the shared settings for it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Mode::Window => "window",
            Mode::Wallpaper => "wallpaper",
        }
    }
}

/// What the startup window shows (`window.splash`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SplashSource {
    /// The shipped OpenOsaka splash.
    #[default]
    Openosaka,
    /// The original game's startup bitmap, from the imported content.
    Original,
    /// No startup window.
    Off,
    /// A PNG file chosen by the player.
    Image(std::path::PathBuf),
}

impl SplashSource {
    /// The `window.splash` text of the keyword choices.
    pub(crate) const OPENOSAKA: &'static str = "openosaka";
    pub(crate) const ORIGINAL: &'static str = "original";
    pub(crate) const OFF: &'static str = "off";
}

/// Which in-game menu the window opens (`window.menu`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuKind {
    /// The OpenOsaka menu: settings, saves and mods.
    #[default]
    OpenOsaka,
    /// The original game's own settings panel.
    Original,
}

/// The colours of the OpenOsaka menu (`interface.menu_theme`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuTheme {
    /// Light from 6:00 to 18:00 of the game day, dark otherwise.
    #[default]
    Room,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

/// How much the OpenOsaka menu moves (`interface.menu_motion`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuMotion {
    /// Turns, pops and flights.
    #[default]
    Full,
    /// Fades or nothing.
    Reduced,
}

/// Which GPU renders (`graphics.gpu`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Gpu {
    /// The frontend's own preference: the window the high-performance adapter, the wallpaper the low-power one.
    #[default]
    Auto,
    /// The high-performance adapter, for both frontends.
    HighPerformance,
    /// The low-power adapter, for both frontends.
    LowPower,
    /// The adapter whose name contains this text, compared case-insensitively.
    Named(String),
}

impl Gpu {
    /// The `graphics.gpu` text of the keyword choices.
    pub(crate) const AUTO: &'static str = "auto";
    pub(crate) const HIGH_PERFORMANCE: &'static str = "high-performance";
    pub(crate) const LOW_POWER: &'static str = "low-power";

    /// The `graphics.gpu` text of the choice.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Auto => Self::AUTO,
            Self::HighPerformance => Self::HIGH_PERFORMANCE,
            Self::LowPower => Self::LOW_POWER,
            Self::Named(name) => name,
        }
    }
}
