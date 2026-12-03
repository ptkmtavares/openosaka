//! Cursors, startup splash and clip masks. All lossless and single-level: the UI uses exact pixels.

use crate::original::parse_clippers;
use crate::original::pe_resource::{cursor, startup_bitmap};
use crate::texture::{encode_lossless_r8_no_mips, encode_lossless_rgba_no_mips};
use crate::{ContentWriter, CursorEntry, ImportError, Result};

/// `(logical name, cursor group resource id)`.
const CURSORS: [(&str, u32); 3] = [("ui/cursor_move", 138), ("ui/cursor_rotate", 139), ("ui/cursor_pay", 141)];
/// Clip mask canvas sizes (square).
const CLIP_SIZES: [u32; 3] = [640, 800, 1200];
/// Mask value of a covered pixel in a `ui/clip_<size>` mask (single-channel `R8`, full coverage).
const MASK_ON: u8 = 255;

fn format_err(e: impl std::fmt::Display) -> ImportError {
    ImportError::Format(e.to_string())
}

/// Imports the splash (`ui/splash`), the three cursors and the `Window&Clip` masks (`ui/clip_<n>`, R8: 255 visible,
/// 0 colour-keyed). Returns the cursor hotspots.
pub fn import_ui(exe: &[u8], clipper_pack: &[u8], out: &mut ContentWriter) -> Result<Vec<CursorEntry>> {
    let splash = startup_bitmap(exe).map_err(format_err)?;
    out.put("ui/splash", "ktx2", &encode_lossless_rgba_no_mips(splash.width, splash.height, &splash.rgba)?)?;
    let mut entries = Vec::with_capacity(CURSORS.len());
    for (logical, group) in CURSORS {
        let c = cursor(exe, group).map_err(format_err)?;
        out.put(logical, "ktx2", &encode_lossless_rgba_no_mips(c.image.width, c.image.height, &c.image.rgba)?)?;
        entries.push(CursorEntry { logical: logical.to_owned(), hotspot: [c.hotspot.0, c.hotspot.1] });
    }
    let sizes = CLIP_SIZES.map(|size| (size, size));
    let masks = parse_clippers(clipper_pack, &sizes).map_err(format_err)?;
    for (size, mask) in CLIP_SIZES.into_iter().zip(masks) {
        let (w, h) = (mask.width as usize, mask.height as usize);
        let mut values = vec![0u8; w * h];
        for (y, runs) in mask.rows().iter().enumerate() {
            for &(start, end) in runs {
                values[y * w + start as usize..y * w + end as usize].fill(MASK_ON);
            }
        }
        out.put(&format!("ui/clip_{size}"), "ktx2", &encode_lossless_r8_no_mips(mask.width, mask.height, &values)?)?;
    }
    Ok(entries)
}
