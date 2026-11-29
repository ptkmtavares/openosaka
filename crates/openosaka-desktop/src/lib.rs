//! Native desktop identity and system tray integration for the two frontends.

#[cfg(feature = "dialogs")]
pub mod dialogs;
#[cfg(any(target_os = "linux", windows))]
pub mod handoff;
#[cfg(any(target_os = "linux", windows))]
pub mod tray;
#[cfg(windows)]
pub mod windows_error;

use std::io::{self, Cursor};

/// Decodes the bundled small-size brand icon as RGBA8 pixels and returns its width and height.
pub fn icon_pixels() -> io::Result<(Vec<u8>, u32, u32)> {
    let source = include_bytes!("../../../assets/brand/icons/icon-32.png");
    let mut reader = png::Decoder::new(Cursor::new(source)).read_info().map_err(io::Error::other)?;
    let size = reader.output_buffer_size().ok_or_else(|| io::Error::other("desktop icon is too large"))?;
    let mut pixels = vec![0; size];
    let info = reader.next_frame(&mut pixels).map_err(io::Error::other)?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err(io::Error::other("desktop icon must be RGBA8"));
    }
    Ok((pixels, info.width, info.height))
}

/// How the desktop writes a speed, in thousandths of the original's: `x0.5`, `x1`, `x10`. The tray's Speed menu and the
/// frontend's console line use it.
pub fn speed_label(milli: u32) -> String {
    format!("x{}", f64::from(milli) / 1000.0)
}
