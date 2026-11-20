use std::{sync::Arc, time::Instant};

use openosaka_content::ContentStore;
use openosaka_render::Splash;
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event_loop::ActiveEventLoop,
    window::{Window, WindowLevel},
};

use crate::cursor::Cursors;

use super::TITLE;
use super::window::{App, create_window};

/// The original startup window: a borderless, topmost, centred window showing the executable's bitmap with its
/// green colour key transparent (`00458c10`; the importer stores the key as alpha 0).
pub(super) struct StartupSplash {
    pub(super) image: Image,
    pub(super) window: Option<Arc<Window>>,
    pub(super) renderer: Option<Splash>,
    /// When it may close.
    pub(super) until: Option<Instant>,
}

/// The decoded startup bitmap (RGBA8, top row first).
pub(super) struct Image {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) rgba: Vec<u8>,
}

impl StartupSplash {
    pub(super) fn new(image: Image, until: Instant) -> Self {
        Self { image, window: None, renderer: None, until: Some(until) }
    }
}

/// The startup bitmap (`ui/splash`); a missing or unreadable image only costs the startup window.
pub(super) fn load_splash(content: &ContentStore) -> Option<Image> {
    match content.load_splash() {
        Ok(texture) => Some(Image { width: texture.width, height: texture.height, rgba: texture.base_rgba().to_vec() }),
        Err(error) => {
            eprintln!("openosaka: startup_hud: no startup image ({error}); starting without it");
            None
        }
    }
}

impl App<'_, '_> {
    /// Shows the startup window and starts its minimum display time.
    pub(super) fn open_splash(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let (display, backend) = (self.display.clone(), self.backend);
        let splash = self.splash.active.as_mut().ok_or("no startup image")?;
        let (width, height) = (splash.image.width, splash.image.height);
        let mut attributes = Window::default_attributes()
            .with_title("test")
            .with_inner_size(PhysicalSize::new(width, height))
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_window_level(WindowLevel::AlwaysOnTop);
        // Centred on the primary screen (`GetSystemMetrics`, `00458c75..00458ca5`); a compositor may place it itself.
        if let Some(monitor) = event_loop.primary_monitor().or_else(|| event_loop.available_monitors().next()) {
            let (origin, size) = (monitor.position(), monitor.size());
            attributes = attributes.with_position(PhysicalPosition::new(
                origin.x + (size.width as i32 - width as i32) / 2,
                origin.y + (size.height as i32 - height as i32) / 2,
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
        match create_window(event_loop, TITLE, self.initial_size, self.fullscreen, self.clip) {
            Ok(window) => self.window = Some(Arc::new(window)),
            Err(error) => return self.fail(event_loop, error),
        }
        if self.clip
            && let Err(error) = self.apply_clip()
        {
            return self.fail(event_loop, format!("window_clip=on: {error}"));
        }
        self.apply_startup_window_settings();
        match Cursors::load(event_loop, self.content) {
            Ok(cursors) => self.cursor.cursors = Some(cursors),
            Err(error) => eprintln!("openosaka: the original cursors are not loaded, the system cursor stays: {error}"),
        }
        if std::mem::take(&mut self.splash.startup_pause) {
            self.set_paused(false);
        }
    }
}
