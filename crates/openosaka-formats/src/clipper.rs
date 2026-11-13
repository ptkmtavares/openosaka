//! `clipper/clipper00.bin`: the `Window&Clip` (`WindowMode` 0) window shape masks.
//!
//! The pack is one whole-file word XOR (`CLIPPER_KEY`; the decoded first bytes are a `BM` header and the zero
//! words dominate the encoded file, CONFIRMED) holding three concatenated 8bpp `BI_RGB` bitmaps of
//! 640x640, 800x800 and 1200x1200 (the `WindowConfig` 0/1/2 square clipped canvases, `0045a550` branch). The
//! original (`FUN_00427920`) asks for `clipper/clipper_%d_%d.bmp`, builds a region from the rows of every pixel that is
//! not the colour key `0x00ff00` (`FUN_00456980`, `FUN_00456af0`, `FUN_00456eb0`: one `CreateRectRgn` per run,
//! `RGN_OR`) and installs it with `SetWindowRgn` (`FUN_00427880`). Bottom-up bitmaps are displayed upright
//! (LIKELY: the speech-bubble tail is at the lower left; the original's row flip is not separately verified).

use crate::container::decode_pack;

/// Whole-pack XOR key.
pub const CLIPPER_KEY: u32 = 0xd274_5ab9;

/// Largest accepted clipper bitmap side, in pixels. The shipped packs are at most 1200 px per side; this is a
/// sanity bound that rejects corrupt headers before the mask is built. It is a loader limit, not an original value.
const MAX_BITMAP_SIDE: i32 = 8192;
/// Palette entries of an 8bpp bitmap (2^8). A stored count of 0 means all 256 entries, per the BMP convention.
const MAX_PALETTE_COLOURS: u32 = 256;

/// Visible (non-key) pixels of one clipper bitmap as per-row runs, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipMask {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `[x_start, x_end)` runs of each row.
    rows: Vec<Vec<(u32, u32)>>,
}

impl ClipMask {
    /// `[x_start, x_end)` visible runs of each row, top row first.
    pub fn rows(&self) -> &[Vec<(u32, u32)>] {
        &self.rows
    }

    /// Rectangles `(x, y, w, h)` covering the visible pixels, with the mask scaled to a `size` client area
    /// (nearest row, start floored and end ceiled) and identical vertically adjacent rows merged.
    pub fn rectangles(&self, size: (u32, u32)) -> Vec<(u32, u32, u32, u32)> {
        let (w, h) = (u64::from(self.width), u64::from(self.height));
        let mut out: Vec<(u32, u32, u32, u32)> = Vec::new();
        let mut previous: Option<Vec<(u32, u32)>> = None;
        let mut start_row = 0;
        let flush = |out: &mut Vec<_>, runs: &[(u32, u32)], from: u32, to: u32| {
            out.extend(runs.iter().map(|&(a, b)| (a, from, b - a, to - from)));
        };
        for y in 0..size.1 {
            let source = &self.rows[(u64::from(y) * h / u64::from(size.1)) as usize];
            let scaled: Vec<(u32, u32)> = source
                .iter()
                .map(|&(a, b)| {
                    (
                        (u64::from(a) * u64::from(size.0) / w) as u32,
                        ((u64::from(b) * u64::from(size.0)).div_ceil(w)) as u32,
                    )
                })
                .collect();
            if previous.as_ref() != Some(&scaled) {
                if let Some(runs) = previous.take() {
                    flush(&mut out, &runs, start_row, y);
                }
                start_row = y;
                previous = Some(scaled);
            }
        }
        if let Some(runs) = previous {
            flush(&mut out, &runs, start_row, size.1);
        }
        out
    }
}

fn le16(bytes: &[u8], at: usize) -> Result<u16, String> {
    bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(|| "clipper bitmap truncated".to_owned())
}

fn le32(bytes: &[u8], at: usize) -> Result<u32, String> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| "clipper bitmap truncated".to_owned())
}

/// Decodes `pack` (the file as stored) and returns the mask of the `size` bitmap. Strict: every bitmap in the pack
/// must be a well-formed 8bpp uncompressed `BM`, the pack must be consumed exactly, and `size` must be present.
pub fn parse_clipper(pack: &[u8], size: (u32, u32)) -> Result<ClipMask, String> {
    let mut decoded = pack.to_vec();
    decode_pack(&mut decoded, CLIPPER_KEY);
    let mut at = 0;
    let mut found = None;
    while at < decoded.len() {
        let rest = &decoded[at..];
        if rest.get(..2) != Some(b"BM") {
            return Err(format!("clipper pack: no bitmap at byte {at}"));
        }
        let file_size = le32(rest, 2)? as usize;
        if file_size < 54 || file_size > rest.len() {
            return Err(format!("clipper pack: bitmap at byte {at} declares {file_size} bytes of {}", rest.len()));
        }
        let bitmap = &rest[..file_size];
        let (width, height) = (le32(bitmap, 18)? as i32, le32(bitmap, 22)? as i32);
        if le32(bitmap, 14)? != 40 || le16(bitmap, 26)? != 1 || le16(bitmap, 28)? != 8 || le32(bitmap, 30)? != 0 {
            return Err("clipper bitmap is not an 8bpp uncompressed BITMAPINFOHEADER image".into());
        }
        if width <= 0 || height == 0 || width > MAX_BITMAP_SIDE || height.unsigned_abs() > MAX_BITMAP_SIDE as u32 {
            return Err(format!("clipper bitmap has unsupported size {width}x{height}"));
        }
        if (width.unsigned_abs(), height.unsigned_abs()) == size {
            found = Some((at, file_size));
        }
        at += file_size;
    }
    let (at, file_size) = found.ok_or_else(|| format!("clipper pack has no {}x{} bitmap", size.0, size.1))?;
    mask_of(&decoded[at..at + file_size])
}

fn mask_of(bitmap: &[u8]) -> Result<ClipMask, String> {
    let (width, height) = (le32(bitmap, 18)? as i32 as u32, le32(bitmap, 22)? as i32);
    let top_down = height < 0;
    let height = height.unsigned_abs();
    let colours = match le32(bitmap, 46)? {
        0 => MAX_PALETTE_COLOURS as usize,
        n if n <= MAX_PALETTE_COLOURS => n as usize,
        n => return Err(format!("clipper palette of {n} colours")),
    };
    let palette = bitmap.get(54..54 + colours * 4).ok_or("clipper palette truncated")?;
    // The colour key is COLORREF 0x0000ff00: R 0, G 255, B 0 (palette entries are B, G, R, reserved).
    let key: Vec<bool> = palette.as_chunks::<4>().0.iter().map(|entry| entry[..3] == crate::COLOUR_KEY).collect();
    let pixels = le32(bitmap, 10)? as usize;
    let stride = (width as usize).div_ceil(4) * 4;
    let data = bitmap.get(pixels..pixels + stride * height as usize).ok_or("clipper pixel data truncated")?;
    let mut rows = Vec::with_capacity(height as usize);
    for y in 0..height as usize {
        let stored = if top_down { y } else { height as usize - 1 - y };
        let row = &data[stored * stride..stored * stride + width as usize];
        let mut runs = Vec::new();
        let mut start = None;
        for (x, &index) in row.iter().enumerate() {
            let visible = !key.get(usize::from(index)).copied().ok_or("clipper pixel indexes past its palette")?;
            match (visible, start) {
                (true, None) => start = Some(x as u32),
                (false, Some(from)) => {
                    runs.push((from, x as u32));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(from) = start {
            runs.push((from, width));
        }
        rows.push(runs);
    }
    Ok(ClipMask { width, height, rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 8x4 (or `w`x`h`) bottom-up 8bpp bitmap: palette 0 = key green, 1 = black; `rows` are given top first.
    fn bitmap(w: u32, rows: &[&str]) -> Vec<u8> {
        let h = rows.len() as u32;
        let stride = w.div_ceil(4) * 4;
        let mut b = b"BM".to_vec();
        b.extend((54 + 1024 + stride * h).to_le_bytes());
        b.extend([0; 4]);
        b.extend((54u32 + 1024).to_le_bytes());
        b.extend(40u32.to_le_bytes());
        b.extend(w.to_le_bytes());
        b.extend(h.to_le_bytes());
        b.extend([1, 0, 8, 0]);
        b.extend([0; 24]);
        b[46..50].copy_from_slice(&256u32.to_le_bytes());
        let mut palette = vec![0u8; 1024];
        palette[..4].copy_from_slice(&[0, 255, 0, 0]);
        palette[4..8].copy_from_slice(&[0, 0, 0, 0]);
        b.extend(palette);
        for row in rows.iter().rev() {
            let mut line: Vec<u8> = row.bytes().map(|c| u8::from(c == b'#')).collect();
            line.resize(stride as usize, 0);
            b.extend(line);
        }
        b
    }

    fn encoded(bytes: Vec<u8>) -> Vec<u8> {
        let mut bytes = bytes;
        decode_pack(&mut bytes, CLIPPER_KEY);
        bytes
    }

    #[test]
    fn visible_runs_come_from_non_key_pixels_top_row_first() {
        let pack = encoded([bitmap(4, &[".##.", "####", "....", "#..#"]), bitmap(8, &["########"; 8])].concat());
        let mask = parse_clipper(&pack, (4, 4)).unwrap();
        assert_eq!(mask.rectangles((4, 4)), vec![(1, 0, 2, 1), (0, 1, 4, 1), (0, 3, 1, 1), (3, 3, 1, 1)]);
        assert_eq!(parse_clipper(&pack, (8, 8)).unwrap().rectangles((8, 8)), vec![(0, 0, 8, 8)]);
    }

    #[test]
    fn rectangles_merge_equal_rows_and_scale_to_the_client() {
        let pack = encoded(bitmap(4, &["####", "####", "..##", "..##"]));
        let mask = parse_clipper(&pack, (4, 4)).unwrap();
        assert_eq!(mask.rectangles((4, 4)), vec![(0, 0, 4, 2), (2, 2, 2, 2)]);
        assert_eq!(mask.rectangles((8, 8)), vec![(0, 0, 8, 4), (4, 4, 4, 4)]);
    }

    #[test]
    fn a_missing_size_and_malformed_packs_are_explicit_errors() {
        let pack = encoded(bitmap(4, &["####"; 4]));
        assert!(parse_clipper(&pack, (640, 640)).unwrap_err().contains("no 640x640"));
        assert!(parse_clipper(&pack[..pack.len() - 4], (4, 4)).unwrap_err().contains("declares"));
        let mut padded = pack.clone();
        padded.extend([0; 4]);
        assert!(parse_clipper(&padded, (4, 4)).is_err());
        let mut sixteen = bitmap(4, &["####"; 4]);
        sixteen[28] = 16;
        assert!(parse_clipper(&encoded(sixteen), (4, 4)).unwrap_err().contains("8bpp"));
    }
}
