//! Native desktop integration shared by the frontends: icon, tray, setup dialogs, process handoff and Windows errors.

#[cfg(feature = "dialogs")]
pub mod dialogs;
#[cfg(any(target_os = "linux", windows))]
pub mod handoff;
#[cfg(any(target_os = "linux", windows))]
pub mod tray;
pub mod watch;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_icon_is_usable_by_desktop_trays() {
        let (pixels, width, height) = icon_pixels().expect("bundled icon decodes as RGBA8");
        assert!(width > 0 && height > 0, "the tray icon must have dimensions");
        assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0), "the tray icon must be visible");
    }

    #[test]
    fn speed_labels_show_thousandths_without_unnecessary_zeroes() {
        for (speed, label) in
            [(1, "x0.001"), (500, "x0.5"), (1000, "x1"), (1500, "x1.5"), (10000, "x10"), (u32::MAX, "x4294967.295")]
        {
            assert_eq!(speed_label(speed), label, "speed {speed}");
        }
    }
}
