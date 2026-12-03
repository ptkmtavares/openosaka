//! Resources embedded in `tsu_han.exe` (PE `.rsrc`): the startup bitmap (`BITMAP 146`) and the mouse cursors
//! (`GROUP_CURSOR 138..141`). Evidence: `00458c10` loads bitmap 146 into the shaped `test` window of the startup
//! splash (colour key `0x00ff00`, `SetWindowRgn`); `00426ef0` loads cursor table `00508768` through `LoadImage`.

use super::{ErrorKind, FormatError};

/// DOS header location of the PE header pointer (`e_lfanew`). Source: PE/COFF image format.
const PE_HEADER_POINTER_OFFSET: usize = 0x3c;

/// Resource type of a cursor image.
pub const RT_CURSOR: u32 = 1;
/// Resource type of a bitmap image.
pub const RT_BITMAP: u32 = 2;
/// Resource type of a cursor group directory.
pub const RT_GROUP_CURSOR: u32 = 12;
/// `BITMAP` resource of the startup window.
pub const STARTUP_BITMAP: u32 = 146;

/// Top-down RGBA8 pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Pixel data, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// A cursor image with its hotspot.
pub struct Cursor {
    /// Cursor bitmap.
    pub image: Image,
    /// Hotspot (x, y) in pixels.
    pub hotspot: (u32, u32),
}

fn error(offset: usize, kind: ErrorKind, field: &'static str) -> FormatError {
    FormatError { offset, tag: None, kind, field }
}

fn le16(bytes: &[u8], at: usize, field: &'static str) -> Result<u32, FormatError> {
    bytes
        .get(at..)
        .and_then(|tail| openosaka_core::bytes::ByteReader::new(tail).u16_le())
        .map(u32::from)
        .ok_or_else(|| error(at, ErrorKind::Truncated, field))
}

fn le32(bytes: &[u8], at: usize, field: &'static str) -> Result<u32, FormatError> {
    bytes
        .get(at..)
        .and_then(|tail| openosaka_core::bytes::ByteReader::new(tail).u32_le())
        .ok_or_else(|| error(at, ErrorKind::Truncated, field))
}

/// First data bytes of resource `(kind, id)` (first language).
pub fn find_resource(pe: &[u8], kind: u32, id: u32) -> Result<&[u8], FormatError> {
    let header = le32(pe, PE_HEADER_POINTER_OFFSET, "e_lfanew")? as usize;
    let add = |a: usize, b: usize| {
        a.checked_add(b).ok_or_else(|| error(a, ErrorKind::InvalidReference, "PE offset overflow"))
    };
    if pe.get(header..add(header, 4)?) != Some(b"PE\0\0") {
        return Err(error(header, ErrorKind::InvalidPayload, "PE signature"));
    }
    let count = le16(pe, add(header, 6)?, "section count")? as usize;
    let optional = le16(pe, add(header, 20)?, "optional header size")? as usize;
    let table = add(add(header, 24)?, optional)?;
    let rva_to_file = |rva: u32, length: usize| -> Result<usize, FormatError> {
        for index in 0..count {
            let at = add(table, 40 * index)?;
            let (address, raw_size, raw) = (
                le32(pe, add(at, 12)?, "section")?,
                le32(pe, add(at, 16)?, "section")?,
                le32(pe, add(at, 20)?, "section")?,
            );
            if let Some(offset) = rva.checked_sub(address)
                && offset < raw_size
                && length <= (raw_size - offset) as usize
            {
                return add(raw as usize, offset as usize);
            }
        }
        Err(error(rva as usize, ErrorKind::InvalidReference, "resource RVA outside section data"))
    };
    // PE32 data directory 2 (resources) sits at optional header + 96 + 2 * 8.
    let directory = le32(pe, add(header, 24 + 96 + 16)?, "resource directory")?;
    if directory == 0 {
        return Err(error(header, ErrorKind::InvalidReference, "no resource directory"));
    }
    let root = rva_to_file(directory, 1)?;
    // One level: the entry of `wanted` (`None` = first) in the directory at `at`; returns its offset field.
    let entry = |at: usize, wanted: Option<u32>| -> Result<u32, FormatError> {
        let named = le16(pe, add(at, 12)?, "named entries")? as usize;
        let ids = le16(pe, add(at, 14)?, "id entries")? as usize;
        for index in named..named + ids {
            let slot = add(add(at, 16)?, 8 * index)?;
            if wanted.is_none() || Some(le32(pe, slot, "resource id")?) == wanted {
                return le32(pe, add(slot, 4)?, "resource offset");
            }
        }
        Err(error(at, ErrorKind::InvalidReference, "resource not found"))
    };
    let kind_dir = entry(root, Some(kind))?;
    let id_dir = entry(add(root, (kind_dir & 0x7fff_ffff) as usize)?, Some(id))?;
    let language = entry(add(root, (id_dir & 0x7fff_ffff) as usize)?, None)?;
    let data = add(root, language as usize)?;
    let (rva, size) = (le32(pe, data, "data rva")?, le32(pe, add(data, 4)?, "data size")? as usize);
    let start = rva_to_file(rva, size)?;
    pe.get(start..add(start, size)?).ok_or_else(|| error(start, ErrorKind::Truncated, "resource data"))
}

/// The startup bitmap: bottom-up 24bpp DIB, colour key `(0, 255, 0)` becomes transparent.
pub fn startup_bitmap(pe: &[u8]) -> Result<Image, FormatError> {
    let dib = find_resource(pe, RT_BITMAP, STARTUP_BITMAP)?;
    let (width, height) = (le32(dib, 4, "width")? as i32, le32(dib, 8, "height")? as i32);
    if le16(dib, 12, "planes")? != 1
        || le16(dib, 14, "bit count")? != 24
        || le32(dib, 16, "compression")? != 0
        || width <= 0
        || height <= 0
    {
        return Err(error(0, ErrorKind::Unsupported, "startup bitmap is not an uncompressed 24bpp bottom-up DIB"));
    }
    let (width, height) = (width as usize, height as usize);
    let header = le32(dib, 0, "header size")? as usize;
    let stride = (width * 3).div_ceil(4) * 4;
    let pixels = dib
        .get(header..header + stride * height)
        .ok_or_else(|| error(header, ErrorKind::Truncated, "startup bitmap pixels"))?;
    let mut rgba = Vec::with_capacity(width * height * 4);
    for row in pixels.chunks_exact(stride).rev() {
        for bgr in row[..width * 3].as_chunks::<3>().0 {
            let rgb = [bgr[2], bgr[1], bgr[0]];
            rgba.extend_from_slice(&rgb);
            rgba.push(if rgb == super::COLOUR_KEY { 0 } else { 255 });
        }
    }
    Ok(Image { width: width as u32, height: height as u32, rgba })
}

/// A monochrome cursor of `GROUP_CURSOR group` (its first image): AND mask 1 keeps the screen (transparent), AND 0
/// shows the XOR bit through the two-colour palette.
pub fn cursor(pe: &[u8], group: u32) -> Result<Cursor, FormatError> {
    let directory = find_resource(pe, RT_GROUP_CURSOR, group)?;
    if le16(directory, 2, "group type")? != 2 || le16(directory, 4, "group count")? == 0 {
        return Err(error(0, ErrorKind::InvalidPayload, "cursor group"));
    }
    let data = find_resource(pe, RT_CURSOR, le16(directory, 18, "cursor id")?)?;
    let hotspot = (le16(data, 0, "hotspot x")?, le16(data, 2, "hotspot y")?);
    let dib = &data[4..];
    let (width, double_height) = (le32(dib, 4, "width")? as usize, le32(dib, 8, "height")? as usize);
    if le16(dib, 14, "bit count")? != 1 || width == 0 || width % 8 != 0 || double_height % 2 != 0 {
        return Err(error(0, ErrorKind::Unsupported, "cursor is not a byte-wide 1bpp image"));
    }
    let height = double_height / 2;
    let header = le32(dib, 0, "header size")? as usize;
    let palette = dib.get(header..header + 8).ok_or_else(|| error(header, ErrorKind::Truncated, "cursor palette"))?;
    let stride = width.div_ceil(32) * 4;
    let body = dib
        .get(header + 8..header + 8 + 2 * stride * height)
        .ok_or_else(|| error(header, ErrorKind::Truncated, "cursor masks"))?;
    let (xor, and) = body.split_at(stride * height);
    let bit = |plane: &[u8], x: usize, y: usize| (plane[y * stride + x / 8] >> (7 - x % 8)) & 1;
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let row = height - 1 - y;
        for x in 0..width {
            let (shown, colour) = (bit(and, x, row) == 0, bit(xor, x, row));
            // AND 1 / XOR 1 inverts the screen; it has no fixed colour, so it takes the palette's XOR-1 colour.
            if shown || colour == 1 {
                let at = 4 * usize::from(colour);
                rgba.extend_from_slice(&[palette[at + 2], palette[at + 1], palette[at], 255]);
            } else {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    Ok(Cursor { image: Image { width: width as u32, height: height as u32, rgba }, hotspot: (hotspot.0, hotspot.1) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_resource_rvas_do_not_wrap_or_use_virtual_padding() {
        let mut pe = vec![0u8; 512];
        pe[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        pe[0x40..0x44].copy_from_slice(b"PE\0\0");
        pe[0x46..0x48].copy_from_slice(&1u16.to_le_bytes());
        pe[0x54..0x56].copy_from_slice(&0xe0u16.to_le_bytes());
        let table = 0x40 + 24 + 0xe0;
        pe[table + 8..table + 12].copy_from_slice(&0x100u32.to_le_bytes());
        pe[table + 12..table + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        pe[table + 16..table + 20].copy_from_slice(&0x100u32.to_le_bytes());
        pe[table + 20..table + 24].copy_from_slice(&0xfffffff0u32.to_le_bytes());
        pe[0x40 + 24 + 96 + 16..0x40 + 24 + 96 + 20].copy_from_slice(&0x1020u32.to_le_bytes());
        assert!(find_resource(&pe, RT_BITMAP, 1).is_err());
        pe[table + 16..table + 20].copy_from_slice(&0x10u32.to_le_bytes());
        pe[table + 20..table + 24].copy_from_slice(&0u32.to_le_bytes());
        assert!(find_resource(&pe, RT_BITMAP, 1).is_err());
    }

    #[test]
    fn truncated_resource_id_reports_truncation() {
        let mut pe = vec![0u8; 0x210];
        pe[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        pe[0x40..0x44].copy_from_slice(b"PE\0\0");
        pe[0x46..0x48].copy_from_slice(&1u16.to_le_bytes());
        pe[0x54..0x56].copy_from_slice(&0xe0u16.to_le_bytes());
        let table = 0x40 + 24 + 0xe0;
        pe[table + 12..table + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        pe[table + 16..table + 20].copy_from_slice(&0x100u32.to_le_bytes());
        pe[table + 20..table + 24].copy_from_slice(&0x200u32.to_le_bytes());
        pe[0x40 + 24 + 96 + 16..0x40 + 24 + 96 + 20].copy_from_slice(&0x1000u32.to_le_bytes());
        pe[0x20e..0x210].copy_from_slice(&1u16.to_le_bytes());
        let error = find_resource(&pe, RT_BITMAP, 1).unwrap_err();
        assert!(matches!(error.kind, ErrorKind::Truncated));
    }

    #[test]
    fn resource_directory_in_virtual_padding_is_rejected() {
        let mut pe = vec![0u8; 1024];
        pe[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        pe[0x40..0x44].copy_from_slice(b"PE\0\0");
        pe[0x46..0x48].copy_from_slice(&1u16.to_le_bytes());
        pe[0x54..0x56].copy_from_slice(&0xe0u16.to_le_bytes());
        let table = 0x40 + 24 + 0xe0;
        pe[table + 8..table + 12].copy_from_slice(&0x200u32.to_le_bytes());
        pe[table + 12..table + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        pe[table + 16..table + 20].copy_from_slice(&0x100u32.to_le_bytes());
        pe[table + 20..table + 24].copy_from_slice(&0x200u32.to_le_bytes());
        pe[0x40 + 24 + 96 + 16..0x40 + 24 + 96 + 20].copy_from_slice(&0x1000u32.to_le_bytes());
        let root = 0x200;
        for (offset, id, next) in [(0, RT_BITMAP, 0x8000_0018u32), (0x18, 1, 0x8000_0030), (0x30, 0, 0x48)] {
            pe[root + offset + 14..root + offset + 16].copy_from_slice(&1u16.to_le_bytes());
            pe[root + offset + 16..root + offset + 20].copy_from_slice(&id.to_le_bytes());
            pe[root + offset + 20..root + offset + 24].copy_from_slice(&next.to_le_bytes());
        }
        pe[root + 0x48..root + 0x4c].copy_from_slice(&0x1080u32.to_le_bytes());
        pe[root + 0x4c..root + 0x50].copy_from_slice(&1u32.to_le_bytes());
        pe[root + 0x80] = 42;
        assert_eq!(find_resource(&pe, RT_BITMAP, 1).unwrap(), &[42]);
        pe[0x40 + 24 + 96 + 16..0x40 + 24 + 96 + 20].copy_from_slice(&0x1100u32.to_le_bytes());
        pe.copy_within(root..root + 0x80, root + 0x100);
        assert!(find_resource(&pe, RT_BITMAP, 1).is_err());
    }

    /// The original `tsu_han.exe` bytes (read only, never executed): tier 2, `OPENOSAKA_ORIGINAL` names the game directory.
    fn exe() -> Vec<u8> {
        let path = openosaka_testkit::original().join("tsu_han.exe");
        std::fs::read(&path)
            .unwrap_or_else(|error| panic!("{} unreadable ({error}); check OPENOSAKA_ORIGINAL", path.display()))
    }

    #[test]
    #[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
    fn real_startup_bitmap_is_the_452_square_with_keyed_corners() {
        let exe = exe();
        let image = startup_bitmap(&exe).unwrap();
        assert_eq!((image.width, image.height, image.rgba.len()), (452, 452, 452 * 452 * 4));
        assert_eq!(image.rgba[3], 0, "the top-left pixel is the colour key");
        assert!(image.rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 255));
    }

    #[test]
    #[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
    fn real_cursors_are_32_square_with_the_original_hotspots() {
        let exe = exe();
        for (group, hotspot) in [(138, (15, 15)), (139, (15, 15)), (140, (15, 15)), (141, (15, 15))] {
            let cursor = cursor(&exe, group).unwrap();
            assert_eq!((cursor.image.width, cursor.image.height, cursor.hotspot), (32, 32, hotspot), "group {group}");
            assert!(cursor.image.rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 255));
        }
        assert!(find_resource(&exe, RT_BITMAP, 9999).is_err());
    }

    #[test]
    fn truncated_input_is_an_error_not_a_panic() {
        assert!(find_resource(&[], RT_BITMAP, 1).is_err());
        assert!(find_resource(&[0; 0x40], RT_BITMAP, 1).is_err());
    }
}
