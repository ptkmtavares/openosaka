//! Native window identity for the startup and game windows.

use winit::window::{Icon, Window, WindowAttributes};

#[cfg(target_os = "linux")]
const APP_ID: &str = "openosaka";

pub(super) fn attributes() -> WindowAttributes {
    let icon = match load_icon() {
        Ok(icon) => Some(icon),
        Err(error) => {
            openosaka_runtime::warning!("window", "cannot load OpenOsaka's window icon: {error}");
            None
        }
    };
    let attributes = Window::default_attributes().with_title(super::TITLE).with_window_icon(icon.clone());
    #[cfg(target_os = "linux")]
    let attributes = {
        use winit::platform::wayland::WindowAttributesExtWayland;
        attributes.with_name(APP_ID, APP_ID)
    };
    #[cfg(windows)]
    let attributes = {
        use winit::platform::windows::WindowAttributesExtWindows;
        attributes.with_taskbar_icon(icon)
    };
    attributes
}

fn load_icon() -> Result<Icon, Box<dyn std::error::Error>> {
    let (rgba, width, height) = openosaka_desktop::icon_pixels()?;
    Ok(Icon::from_rgba(rgba, width, height)?)
}
