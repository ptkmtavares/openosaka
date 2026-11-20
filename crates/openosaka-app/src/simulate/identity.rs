//! Native window identity for the startup and game windows.

use winit::window::{Icon, Window, WindowAttributes};

#[cfg(target_os = "linux")]
const APP_ID: &str = "openosaka";

pub(super) fn attributes() -> WindowAttributes {
    let icon = match load_icon() {
        Ok(icon) => Some(icon),
        Err(error) => {
            eprintln!("warning: cannot load OpenOsaka's window icon: {error}");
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
    let source = include_bytes!("../../../../assets/brand/icons/icon-32.png");
    let mut reader = png::Decoder::new(std::io::Cursor::new(source)).read_info()?;
    let size = reader.output_buffer_size().ok_or("window icon is too large")?;
    let mut rgba = vec![0; size];
    let info = reader.next_frame(&mut rgba)?;
    Ok(Icon::from_rgba(rgba, info.width, info.height)?)
}
