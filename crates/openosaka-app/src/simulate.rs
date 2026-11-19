//! Autonomous mode: `openosaka-sim` drives the scene through `AutonomousScene`. Modern pacing runs a fixed game
//! clock (times `game.speed`) on its own thread; original pacing runs one update per presented frame
//! Presentation reads the latest prepared state.
//!
//! Window mode also owns the original CONFIGMENU panel (`crate::menu`): it pauses the game at a pass boundary
//! (modern: acknowledged by `Wake::PauseApplied`; original/coupled: locally), draws over the last game frame and
//! applies each control to its real owner. The wallpaper has none of this.
#[cfg(feature = "window")]
mod battery;
#[cfg(feature = "window")]
mod hud;
#[cfg(feature = "window")]
mod input;
#[cfg(feature = "window")]
mod present;
#[cfg(feature = "window")]
mod splash;
#[cfg(feature = "window")]
mod window;
#[cfg(feature = "window")]
use window::windowed;

#[cfg(feature = "window")]
use std::time::{Duration, Instant};
use std::{error::Error, path::PathBuf};

use openosaka_config::{Backend, Fit, Fullscreen, Pacing, Persistence, Settings};
use openosaka_content::ContentStore;
#[cfg(feature = "window")]
use openosaka_render::canvas_region;
use openosaka_runtime::{CameraPointer, Console, WorldSpec, headless, with_world};
#[cfg(feature = "window")]
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(feature = "window")]
use winit::window::Window;

#[cfg(feature = "window")]
const TITLE: &str = "OpenOsaka";
/// The original waits one second after the Quit confirm sound before closing (`Sleep(1000)`, `0042ab33..abc1`).
#[cfg(feature = "window")]
const QUIT_DELAY: Duration = Duration::from_millis(1000);

/// Prints one console line of the world on stdout: the world never prints, this frontend owns stdout.
fn print_line(line: std::fmt::Arguments<'_>) {
    println!("{line}");
}

#[cfg_attr(
    not(feature = "window"),
    expect(dead_code, reason = "window-only settings; only the window frontend reads them")
)]
pub(crate) struct Options {
    /// Imported content directory (`Settings::content_dir`): holds `base/content.toml`.
    pub content: PathBuf,
    pub seed: Option<u32>,
    pub backend: Backend,
    /// `fit` setting: only the scene target and 3D view change; the canvas region (clicks) does not.
    pub fit: Fit,
    pub headless_passes: Option<u64>,
    /// Window mode: after this many update callbacks, read back the presented frame to a PPM and exit.
    pub capture: Option<(u64, PathBuf)>,
    /// Initial world seconds instead of the constructor's 64800f (explicit experiment input).
    pub world_seconds: Option<f32>,
    /// Project pacing setting; not part of `tsu_han.cfg`.
    pub pacing: Pacing,
    /// Scripted left clicks `(simulation update, window x, window y)` (`--click`, repeatable).
    pub clicks: Vec<(u64, i32, i32)>,
    /// Initial inner size in physical pixels; the canvas size when `None`.
    pub size: Option<(u32, u32)>,
    pub fullscreen: Fullscreen,
    pub vsync: bool,
    /// Presentation cap in frames per second; `None` is uncapped. With original pacing it is the game speed.
    pub max_fps: Option<u32>,
    /// Where the power state is read from for `display.battery_fps`; `None` is the system's own. A fixture directory
    /// for the tests and `openosaka debug power`, never the user's `/sys`.
    pub sysfs_root: Option<PathBuf>,
    /// Explicit modern audio override; `None` = `openosaka_config::DEFAULT_AUDIO` (on, the shipped `SoundMode` 1).
    pub audio: Option<bool>,
    /// Master volume percent (modern control, not a proved original curve).
    pub volume: u8,
    /// Resolved profile; `None` is stateless.
    pub persistence: Option<Persistence>,
    pub visual: openosaka_config::VisualOptions,
    /// File settings with the CLI overrides applied: the menu's baseline and the document it edits.
    pub settings: Settings,
    /// The CLI values that win over the file, re-applied after every settings write.
    pub overrides: openosaka_config::Overrides,
    /// Where this session is journaled; `None` records nothing (`debug.journal = false`, or no state directory).
    pub journal: Option<openosaka_runtime::journal::JournalSpec>,
}

/// The directories the settings file may not live in or alias: the content directory and the mods directory (sources,
/// zips, `order.txt`), like the profile's protected list.
pub(crate) fn settings_protected(content: &std::path::Path, settings: &Settings) -> Vec<PathBuf> {
    vec![content.to_path_buf(), settings.mods_dir()]
}

/// Maps a window-physical cursor position to a pixel of `ui` through the inverse of `canvas_region` (the bars'
/// `present_rect`, or the exact centred canvas region of a widening `fit=expand`), flooring once from the
/// fractional position; `None` outside the region (black bars, or the widened 3D side areas) or when the
/// surface is degenerate. `ui == canvas` is the plain canvas pixel, the identity floor of the position.
#[cfg(feature = "window")]
fn ui_click(
    ui: (u32, u32),
    canvas: (u32, u32),
    surface: (u32, u32),
    fit: Fit,
    (x, y): (f64, f64),
) -> Option<(i32, i32)> {
    let (rx, ry, rw, rh) = canvas_region(canvas, surface, fit)?;
    let (u, v) = (x - rx, y - ry);
    if !(0.0..rw).contains(&u) || !(0.0..rh).contains(&v) {
        return None;
    }
    Some(((u * f64::from(ui.0) / rw).floor() as i32, (v * f64::from(ui.1) / rh).floor() as i32))
}

pub(crate) fn run(options: Options) -> Result<(), Box<dyn Error>> {
    #[cfg(feature = "window")]
    let began = Instant::now();
    if options.pacing == Pacing::Original && options.settings.speed_milli != 1000 {
        return Err("game.speed applies only to game.pacing = \"modern\" (original is bound to the frame rate)".into());
    }
    if options.headless_passes.is_none() && options.settings.window_clip && options.fullscreen == Fullscreen::Borderless
    {
        return Err(
            "window.clip = true (Window&Clip) and display.fullscreen = \"borderless\" exclude each other".into()
        );
    }
    let windowed_run = options.headless_passes.is_none();
    #[cfg(not(feature = "window"))]
    if windowed_run {
        crate::compiled_out("window", "a window run (only `play --headless` runs here)");
        return Err("nothing to run".into());
    }
    let hud_allowed = windowed_run;
    let pointer = CameraPointer::default();
    let content = ContentStore::open_with_mods(&options.content, &options.settings.mods_dir())
        .map_err(|error| format!("content at {}: {error}", options.content.display()))?;
    let spec = WorldSpec {
        content: &content,
        seed: options.seed,
        world_seconds: options.world_seconds,
        pacing: options.pacing,
        visual: options.visual,
        resolution: options.settings.resolution,
        camera_auto: options.settings.camera_auto,
        hirahira: options.settings.hirahira,
        menu: hud_allowed,
        initialize: windowed_run && options.settings.initialize,
        clip: windowed_run && options.settings.window_clip,
        audio: options.audio,
        volume: options.volume,
        mute_when_hidden: options.settings.mute_when_hidden,
        headless: !windowed_run,
        clicks: options.clicks.clone(),
        pointer: &pointer,
        persistence: options.persistence.clone(),
        autobuy_ms: options.settings.autobuy.then_some(options.settings.autobuy_windup_ms),
        console: Console::to(&print_line),
        journal: options.journal.clone(),
    };
    with_world(spec, |input| match options.headless_passes {
        Some(passes) => headless(&mut input.build()?, passes).map_err(Into::into),
        #[cfg(feature = "window")]
        None => {
            let journal = input.journal.clone();
            let result = windowed(input, &options, began);
            if let (Err(error), Some(journal)) = (&result, journal) {
                journal.fail(&error.to_string());
            }
            result
        }
        #[cfg(not(feature = "window"))]
        None => unreachable!("a window run is refused above"),
    })
}

/// Whether this window system lets a client place a window and set its stacking level (X11, Win32). Wayland
/// does not (winit 0.30 documents `set_outer_position`/`set_window_level` as unsupported there).
#[cfg(feature = "window")]
fn can_place_window(window: &Window) -> bool {
    window.window_handle().is_ok_and(|handle| {
        matches!(handle.as_raw(), RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_) | RawWindowHandle::Win32(_))
    })
}

#[cfg(test)]
#[cfg(feature = "window")]
mod tests {
    use openosaka_config::Fit;

    fn canvas_click(canvas: (u32, u32), surface: (u32, u32), position: (f64, f64)) -> Option<(i32, i32)> {
        super::ui_click(canvas, canvas, surface, Fit::Bars, position)
    }

    /// A proportional UI floors once from the fractional canvas position, never from an already floored pixel.
    #[test]
    fn ui_click_floors_once_from_the_fractional_position() {
        // 1280x1024 canvas shown 1:1: UI 600x480 -> factor 0.46875.
        let ui = |x: f64, y: f64| super::ui_click((600, 480), (1280, 1024), (1280, 1024), Fit::Bars, (x, y));
        assert_eq!(ui(2.1, 2.1), Some((0, 0)));
        assert_eq!(ui(2.2, 2.3), Some((1, 1)));
        assert_eq!(ui(1279.99, 1023.99), Some((599, 479)));
        assert_eq!(ui(1280.0, 5.0), None);
    }

    #[test]
    fn canvas_click_is_the_floor_at_identity() {
        assert_eq!(canvas_click((640, 480), (640, 480), (0.0, 0.0)), Some((0, 0)));
        assert_eq!(canvas_click((640, 480), (640, 480), (12.9, 7.5)), Some((12, 7)));
        assert_eq!(canvas_click((640, 480), (640, 480), (639.99, 479.99)), Some((639, 479)));
        assert_eq!(canvas_click((640, 480), (640, 480), (640.0, 10.0)), None);
        assert_eq!(canvas_click((640, 480), (640, 480), (-0.5, 10.0)), None);
    }

    #[test]
    fn canvas_click_pillarboxes_4_3_in_16_9() {
        // 1920x1080 surface: content 1440x1080 at x=240.
        let c = (640, 480);
        let s = (1920, 1080);
        assert_eq!(canvas_click(c, s, (239.9, 500.0)), None);
        assert_eq!(canvas_click(c, s, (240.0, 0.0)), Some((0, 0)));
        assert_eq!(canvas_click(c, s, (960.0, 540.0)), Some((320, 240)));
        assert_eq!(canvas_click(c, s, (1679.9, 1079.9)), Some((639, 479)));
        assert_eq!(canvas_click(c, s, (1680.0, 500.0)), None);
        assert_eq!(canvas_click(c, s, (960.0, 1080.0)), None);
    }

    #[test]
    fn canvas_click_pillarboxes_5_4_in_16_9() {
        // 1920x1080 surface: content 1350x1080 at x=285.
        let c = (1280, 1024);
        let s = (1920, 1080);
        assert_eq!(canvas_click(c, s, (284.9, 10.0)), None);
        assert_eq!(canvas_click(c, s, (285.0, 0.0)), Some((0, 0)));
        assert_eq!(canvas_click(c, s, (1634.9, 1079.9)), Some((1279, 1023)));
        assert_eq!(canvas_click(c, s, (1635.0, 10.0)), None);
    }

    #[test]
    fn canvas_click_scales_hidpi_surfaces_and_rejects_empty_ones() {
        // 2x HiDPI 1440x900 window: surface 2880x1800, content 2400x1800 at x=240.
        assert_eq!(canvas_click((800, 600), (2880, 1800), (1440.0, 900.0)), Some((400, 300)));
        assert_eq!(canvas_click((800, 600), (2880, 1800), (239.0, 900.0)), None);
        assert_eq!(canvas_click((800, 600), (0, 0), (0.0, 0.0)), None);
        assert_eq!(canvas_click((800, 600), (640, 0), (1.0, 0.0)), None);
    }

    /// `fit=expand` draws the 3D view over the whole surface, but the canvas (overlays, clicks) stays the exact
    /// centred region the shader keeps: clicks in the widened side areas are no-ops, as in the bars.
    #[test]
    fn expand_click_region_is_the_centred_canvas_including_odd_margins() {
        let expand = |canvas, surface, x| super::ui_click(canvas, canvas, surface, Fit::Expand, (x, 700.0));
        // 2560x1440, canvas 1280x1024: region x = 380..2180.
        assert_eq!(expand((1280, 1024), (2560, 1440), 379.9), None);
        assert_eq!(expand((1280, 1024), (2560, 1440), 380.0), Some((0, 497)));
        assert_eq!(expand((1280, 1024), (2560, 1440), 2179.9).map(|(x, _)| x), Some(1279));
        assert_eq!(expand((1280, 1024), (2560, 1440), 2180.0), None);
        // 1921x1080: region x = 285.5..1635.5, the half pixel the shader centres on.
        assert_eq!(expand((1280, 1024), (1921, 1080), 285.4), None);
        assert_eq!(expand((1280, 1024), (1921, 1080), 285.5).map(|(x, _)| x), Some(0));
        assert_eq!(expand((1280, 1024), (1921, 1080), 1635.4).map(|(x, _)| x), Some(1279));
        assert_eq!(expand((1280, 1024), (1921, 1080), 1635.5), None);
        // Not wider: the bars region.
        assert_eq!(
            super::ui_click((1280, 1024), (1280, 1024), (1080, 1920), Fit::Expand, (540.0, 960.0)),
            canvas_click((1280, 1024), (1080, 1920), (540.0, 960.0))
        );
    }

    /// The menu's settings writes may not land in the content directory or in the mods directory.
    #[test]
    fn the_settings_writer_protects_the_content_and_the_mods_directories() {
        let dir = openosaka_testkit::Scratch::new("app-protected");
        let (content, mods) = (dir.join("content"), dir.join("mods"));
        std::fs::create_dir_all(&content).unwrap();
        std::fs::create_dir_all(&mods).unwrap();
        let settings = openosaka_config::Settings {
            mods: Some(mods.clone()),
            source: Some(mods.join("settings.toml")),
            ..openosaka_config::Settings::default()
        };
        let protected = super::settings_protected(&content, &settings);
        assert_eq!(protected, [content.clone(), mods.clone()]);
        // `persist` passes exactly this list: a settings file inside `mods/` is refused and nothing is written.
        assert!(settings.update(&[openosaka_config::Change::Set("audio.volume", "5")], &protected).is_err());
        assert!(!mods.join("settings.toml").exists());
    }

    /// Presentation pauses while the window is covered or its requested redraw has gone unanswered for a quarter
    /// second (a throttled frame callback), and runs again as soon as neither holds.
    #[test]
    fn presentation_pauses_while_covered_or_a_redraw_goes_unanswered() {
        use std::time::{Duration, Instant};
        let paused = super::present::presentation_paused;
        let at = Instant::now();
        let later = |ms: u64| at + Duration::from_millis(ms);
        // Nothing is outstanding: presenting.
        assert!(!paused(false, None, later(10_000)));
        // A request answered within a refresh (42 ms at 24 Hz) is not starvation.
        assert!(!paused(false, Some(at), later(42)));
        assert!(!paused(false, Some(at), later(249)));
        // Unanswered for a quarter second: the compositor throttles the window's frame callbacks.
        assert!(paused(false, Some(at), later(250)));
        assert!(paused(false, Some(at), later(1000)));
        // Covered: paused even with nothing outstanding, and after the callback arrives.
        assert!(paused(true, None, at));
        assert!(paused(true, Some(at), at));
        // A clock that reads earlier than the request is not starvation.
        assert!(!paused(false, Some(later(500)), at));
    }
}
