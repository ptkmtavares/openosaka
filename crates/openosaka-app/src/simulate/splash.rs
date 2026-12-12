use std::{ffi::OsStr, io::Cursor, path::Path, sync::Arc, time::Instant};

use openosaka_config::SplashSource;
use openosaka_content::ContentStore;
use openosaka_render::Splash;
use winit::{
    dpi::{LogicalSize, PhysicalPosition},
    event_loop::ActiveEventLoop,
    window::{Window, WindowLevel},
};

use crate::cursor::Cursors;

use super::identity;
use super::window::{App, create_window};

/// The shipped splash (`window.splash = "openosaka"`): the brand emblem with its item stickers and the credit to the
/// original game, rendered at [`HIGH_DENSITY`] times the size it is shown at.
const OPENOSAKA_PNG: &[u8] = include_bytes!("../../../../assets/brand/splash/splash-openosaka.png");
/// Pixels per logical pixel of the shipped splash and of a player's file named `…@2x`.
const HIGH_DENSITY: u32 = 2;
/// A file whose name ends so (before the extension) holds [`HIGH_DENSITY`] pixels per logical pixel; any other holds
/// one, as the original's bitmap does.
const HIGH_DENSITY_SUFFIX: &str = "@2x";
/// The most pixels a splash image may hold: 4096 × 4096, 64 MiB as RGBA8. A header declaring more would otherwise
/// reserve its decoded size before any pixel is read.
const MAX_PIXELS: u64 = 1 << 24;
/// The startup window never takes more than this share of the screen: a larger image is shrunk to fit.
const SCREEN_SHARE: f64 = 0.8;

/// The startup window: a borderless, topmost, centred window showing one image, transparent where the image is (the
/// original's bitmap has its green colour key as alpha 0, `00458c10`).
pub(super) struct StartupSplash {
    pub(super) image: Image,
    pub(super) window: Option<Arc<Window>>,
    pub(super) renderer: Option<Splash>,
    /// When it may close.
    pub(super) until: Instant,
}

/// A decoded startup image (RGBA8, top row first).
pub(super) struct Image {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) rgba: Vec<u8>,
    /// Pixels per logical pixel: the window is `width / density` logical pixels wide.
    pub(super) density: u32,
}

impl StartupSplash {
    pub(super) fn new(image: Image, until: Instant) -> Self {
        Self { image, window: None, renderer: None, until }
    }
}

/// The image `source` names; `None` shows no startup window. A missing or unreadable image costs only the window: a
/// player's file falls back to the shipped splash.
pub(super) fn load_splash(source: &SplashSource, content: &ContentStore) -> Option<Image> {
    match source {
        SplashSource::Off => None,
        SplashSource::Openosaka => shipped(),
        SplashSource::Original => match content.load_splash() {
            Ok(texture) => Some(Image {
                width: texture.width,
                height: texture.height,
                rgba: texture.base_rgba().to_vec(),
                density: 1,
            }),
            Err(error) => {
                openosaka_runtime::warning!(
                    "window",
                    "window.splash: no original startup image ({error}); starting without it"
                );
                None
            }
        },
        SplashSource::Image(path) => custom(path),
    }
}

fn shipped() -> Option<Image> {
    match decode_png(OPENOSAKA_PNG, HIGH_DENSITY) {
        Ok(image) => Some(image),
        Err(error) => {
            openosaka_runtime::warning!(
                "window",
                "window.splash: the shipped splash is not shown ({error}); starting without it"
            );
            None
        }
    }
}

/// A player's PNG at one pixel per logical pixel, or [`HIGH_DENSITY`] when its name ends in `@2x`; the shipped splash
/// when it cannot be used.
fn custom(path: &Path) -> Option<Image> {
    let read = || -> Result<Image, String> {
        let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
        let high_density =
            path.file_stem().and_then(OsStr::to_str).is_some_and(|stem| stem.ends_with(HIGH_DENSITY_SUFFIX));
        decode_png(&bytes, if high_density { HIGH_DENSITY } else { 1 })
    };
    match read() {
        Ok(image) => Some(image),
        Err(error) => {
            openosaka_runtime::warning!(
                "window",
                "window.splash: {}: {error}; showing the openosaka splash",
                path.display()
            );
            shipped()
        }
    }
}

/// Decodes any PNG colour type and bit depth to RGBA8; an image of more than [`MAX_PIXELS`] is refused before any
/// pixel memory is reserved.
fn decode_png(bytes: &[u8], density: u32) -> Result<Image, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|error| format!("not a PNG image ({error})"))?;
    let info = reader.info();
    if u64::from(info.width) * u64::from(info.height) > MAX_PIXELS {
        return Err(format!("the image is larger than {MAX_PIXELS} pixels"));
    }
    let mut pixels = vec![0; reader.output_buffer_size().ok_or("the image is too large")?];
    let frame = reader.next_frame(&mut pixels).map_err(|error| format!("not a PNG image ({error})"))?;
    let len = frame.buffer_size();
    let rgba = match frame.color_type {
        png::ColorType::Rgba => {
            pixels.truncate(len);
            pixels
        }
        png::ColorType::Rgb => expand(&pixels[..len], |[r, g, b]| [r, g, b, u8::MAX]),
        png::ColorType::GrayscaleAlpha => expand(&pixels[..len], |[gray, alpha]| [gray, gray, gray, alpha]),
        png::ColorType::Grayscale => expand(&pixels[..len], |[gray]| [gray, gray, gray, u8::MAX]),
        png::ColorType::Indexed => return Err("palette image left unexpanded".into()),
    };
    Ok(Image { width: frame.width, height: frame.height, rgba, density })
}

/// `pixels` in groups of `N` bytes, each turned into one RGBA pixel.
fn expand<const N: usize>(pixels: &[u8], to_rgba: impl Fn([u8; N]) -> [u8; 4]) -> Vec<u8> {
    let groups = pixels.as_chunks::<N>().0;
    let mut rgba = Vec::with_capacity(groups.len() * 4);
    for &group in groups {
        rgba.extend(to_rgba(group));
    }
    rgba
}

/// The window's logical size for an image of `pixels` at `density`, shrunk (keeping its proportions) to
/// [`SCREEN_SHARE`] of the `screen` logical size when it is larger.
fn window_size(pixels: (u32, u32), density: u32, screen: Option<(f64, f64)>) -> (f64, f64) {
    let (width, height) = (f64::from(pixels.0) / f64::from(density), f64::from(pixels.1) / f64::from(density));
    let shrink = screen
        .filter(|(width, height)| *width > 0.0 && *height > 0.0)
        .map_or(1.0, |(w, h)| (w * SCREEN_SHARE / width).min(h * SCREEN_SHARE / height).min(1.0));
    (width * shrink, height * shrink)
}

impl App<'_, '_> {
    /// Shows the startup window and starts its minimum display time.
    pub(super) fn open_splash(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let (display, backend, gpu) = (self.display.clone(), self.backend, self.settings.graphics.gpu.clone());
        let splash = self.splash.active.as_mut().ok_or("no startup image")?;
        let (width, height) = (splash.image.width, splash.image.height);
        let monitor = event_loop.primary_monitor().or_else(|| event_loop.available_monitors().next());
        let scale = monitor.as_ref().map_or(1.0, |monitor| monitor.scale_factor());
        let screen = monitor.as_ref().map(|monitor| {
            let size = monitor.size().to_logical::<f64>(scale);
            (size.width, size.height)
        });
        let (logical_width, logical_height) = window_size((width, height), splash.image.density, screen);
        let mut attributes = identity::attributes()
            .with_inner_size(LogicalSize::new(logical_width, logical_height))
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_window_level(WindowLevel::AlwaysOnTop);
        // Centred on the primary screen (`GetSystemMetrics`, `00458c75..00458ca5`); a compositor may place it itself.
        if let Some(monitor) = &monitor {
            let (origin, size) = (monitor.position(), monitor.size());
            let (shown_width, shown_height) =
                ((logical_width * scale).round() as i32, (logical_height * scale).round() as i32);
            attributes = attributes.with_position(PhysicalPosition::new(
                origin.x + (size.width as i32 - shown_width) / 2,
                origin.y + (size.height as i32 - shown_height) / 2,
            ));
        }
        let window =
            Arc::new(event_loop.create_window(attributes).map_err(|error| format!("creating window: {error}"))?);
        let size = window.inner_size();
        let renderer = Splash::new(
            Arc::clone(&window),
            display,
            (width, height),
            &splash.image.rgba,
            (size.width, size.height),
            backend,
            &gpu,
        )
        .map_err(|error| error.to_string())?;
        window.request_redraw();
        (splash.window, splash.renderer) = (Some(window), Some(renderer));
        Ok(())
    }

    /// The startup window is done (or was never shown): the game window opens and the held game starts.
    pub(super) fn finish_startup(&mut self, event_loop: &ActiveEventLoop) {
        // The renderer goes before its window.
        self.splash.active = None;
        match create_window(event_loop, self.initial_size, self.fullscreen, self.clip) {
            Ok(window) => self.window = Some(Arc::new(window)),
            Err(error) => return self.fail(event_loop, error),
        }
        if self.clip
            && let Err(error) = self.apply_clip()
        {
            return self.fail(event_loop, format!("window.clip = true: {error}"));
        }
        self.apply_startup_window_settings();
        if std::mem::take(&mut self.reload_pending) {
            self.reload_settings();
        }
        match Cursors::load(event_loop, self.content) {
            Ok(cursors) => self.cursor.cursors = Some(cursors),
            Err(error) => openosaka_runtime::warning!(
                "window",
                "the original cursors are not loaded, the system cursor stays: {error}"
            ),
        }
        if std::mem::take(&mut self.splash.startup_pause) {
            self.set_paused(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_testkit::Scratch;

    fn encode(
        (width, height): (u32, u32),
        color: png::ColorType,
        depth: png::BitDepth,
        data: &[u8],
        palette: Option<(&[u8], &[u8])>,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(color);
        encoder.set_depth(depth);
        if let Some((colors, alpha)) = palette {
            encoder.set_palette(colors.to_vec());
            encoder.set_trns(alpha.to_vec());
        }
        encoder.write_header().unwrap().write_image_data(data).unwrap();
        out
    }

    #[test]
    fn every_png_colour_type_decodes_to_rgba8() {
        use png::{
            BitDepth::{Eight, Sixteen},
            ColorType::{Grayscale, GrayscaleAlpha, Indexed, Rgb, Rgba},
        };
        let check = |color, depth, data: &[u8], palette, expected: &[u8]| {
            let image = decode_png(&encode((2, 1), color, depth, data, palette), 1).unwrap();
            assert_eq!((image.width, image.height, image.rgba.as_slice()), (2, 1, expected), "{color:?} {depth:?}");
        };
        check(Rgba, Eight, &[1, 2, 3, 4, 5, 6, 7, 8], None, &[1, 2, 3, 4, 5, 6, 7, 8]);
        check(Rgb, Eight, &[10, 20, 30, 40, 50, 60], None, &[10, 20, 30, 255, 40, 50, 60, 255]);
        check(Grayscale, Eight, &[7, 9], None, &[7, 7, 7, 255, 9, 9, 9, 255]);
        check(
            GrayscaleAlpha,
            Sixteen,
            &[0x80, 0x00, 0xFF, 0x11, 0x10, 0x22, 0x20, 0x33],
            None,
            &[128, 128, 128, 255, 16, 16, 16, 32],
        );
        // Index 0 is transparent through tRNS, index 1 opaque.
        check(Indexed, Eight, &[0, 1], Some((&[255, 0, 0, 0, 255, 0], &[0])), &[255, 0, 0, 0, 0, 255, 0, 255]);
    }

    #[test]
    fn the_shipped_splash_is_a_transparent_high_density_square() {
        let image = decode_png(OPENOSAKA_PNG, HIGH_DENSITY).unwrap();
        let alphas: Vec<u8> = image.rgba.as_chunks::<4>().0.iter().map(|pixel| pixel[3]).collect();
        assert_eq!((image.width, image.density), (image.height, HIGH_DENSITY));
        assert!(alphas.contains(&0) && alphas.contains(&u8::MAX), "cut to its shape, with an opaque body");
    }

    #[test]
    fn a_players_png_keeps_its_density_and_an_unusable_one_shows_the_shipped_splash() {
        let scratch = Scratch::new("splash-custom");
        let dir: &Path = &scratch;
        let png = encode((3, 2), png::ColorType::Rgb, png::BitDepth::Eight, &[0; 18], None);
        let oversize = encode((4097, 4097), png::ColorType::Grayscale, png::BitDepth::One, &vec![0; 513 * 4097], None);
        let write = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let shipped = shipped().unwrap();
        let shipped = (shipped.width, shipped.height, shipped.density);
        let check = |path: &Path, expected: (u32, u32, u32)| {
            let image = custom(path).unwrap();
            assert_eq!((image.width, image.height, image.density), expected, "{}", path.display());
        };
        check(&write("mine.png", &png), (3, 2, 1));
        check(&write("mine@2x.png", &png), (3, 2, HIGH_DENSITY));
        check(&write("not-a-png.png", b"GIF89a not a png"), shipped);
        check(&write("oversize.png", &oversize), shipped);
        check(&dir.join("missing.png"), shipped);
    }

    #[test]
    fn the_window_shrinks_to_the_screen_and_never_grows() {
        let screen = Some((1920.0, 1080.0));
        for (pixels, density, screen, expected) in [
            ((452, 452), 1, screen, (452.0, 452.0)),
            ((1120, 1120), 2, screen, (560.0, 560.0)),
            ((4000, 3000), 1, screen, (1152.0, 864.0)),
            ((4000, 3000), 1, None, (4000.0, 3000.0)),
            ((100, 100), 1, Some((50.0, 50.0)), (40.0, 40.0)),
            ((100, 100), 1, Some((0.0, 0.0)), (100.0, 100.0)),
            ((1, 1), 1, screen, (1.0, 1.0)),
        ] {
            let (width, height) = window_size(pixels, density, screen);
            assert!(
                (width - expected.0).abs() < 1e-9 && (height - expected.1).abs() < 1e-9,
                "{pixels:?}: {width}x{height}"
            );
        }
    }
}
