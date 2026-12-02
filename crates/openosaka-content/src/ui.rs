use crate::Result;
use crate::texture::decode_ktx2_r8_level0;

/// Decoded RGBA8 cursor image with its hotspot in texels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorImage {
    /// Width in texels.
    pub width: u32,
    /// Height in texels.
    pub height: u32,
    /// RGBA8 pixels, row-major from the top-left.
    pub rgba: Vec<u8>,
    /// Hotspot position in texels, from the top-left.
    pub hotspot: (u16, u16),
}

/// Visible (`!= 0`) runs `[x_start, x_end)` per row, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipMask {
    /// Width in texels.
    pub width: u32,
    /// Height in texels.
    pub height: u32,
    rows: Vec<Vec<(u32, u32)>>,
}

impl ClipMask {
    /// Constructs a mask from top-first rows of visible runs.
    pub fn new(width: u32, height: u32, rows: Vec<Vec<(u32, u32)>>) -> Self {
        Self { width, height, rows }
    }

    /// The visible runs, one list per row.
    pub fn rows(&self) -> &[Vec<(u32, u32)>] {
        &self.rows
    }

    /// Rectangles covering the visible pixels scaled to `size`: rows use nearest-neighbour sampling,
    /// run starts are floored, ends are ceiled, and equal adjacent rows are merged.
    pub fn rectangles(&self, size: (u32, u32)) -> Vec<(u32, u32, u32, u32)> {
        if self.width == 0
            || self.height == 0
            || self.rows.len() != self.height as usize
            || self.rows.iter().flatten().any(|&(start, end)| start > end || end > self.width)
        {
            return Vec::new();
        }
        let (w, h) = (u64::from(self.width), u64::from(self.height));
        let mut out: Vec<(u32, u32, u32, u32)> = Vec::new();
        let mut previous: Option<Vec<(u32, u32)>> = None;
        let mut start_row = 0;
        let flush = |out: &mut Vec<_>, runs: &[(u32, u32)], from: u32, to: u32| {
            out.extend(runs.iter().map(|&(a, b)| (a, from, b - a, to - from)));
        };
        for y in 0..size.1 {
            let source = &self.rows[(u64::from(y) * h / u64::from(size.1)) as usize];
            let scaled = || {
                source.iter().map(|&(a, b)| {
                    (
                        (u64::from(a) * u64::from(size.0) / w) as u32,
                        (u64::from(b) * u64::from(size.0)).div_ceil(w) as u32,
                    )
                })
            };
            if !previous.as_ref().is_some_and(|runs| runs.iter().copied().eq(scaled())) {
                if let Some(runs) = previous.take() {
                    flush(&mut out, &runs, start_row, y);
                }
                start_row = y;
                previous = Some(scaled().collect());
            }
        }
        if let Some(runs) = previous {
            flush(&mut out, &runs, start_row, size.1);
        }
        out
    }
}

/// Decodes an R8 KTX2 clip mask whose side must equal `expected_size`.
pub fn decode_clip_mask(bytes: &[u8], expected_size: u32) -> Result<ClipMask> {
    // The header dimensions are checked against `expected_size` before any level is decoded.
    let (width, height, values) = decode_ktx2_r8_level0(bytes, Some(expected_size))?;
    let w = width as usize;
    let h = height as usize;
    let mut rows = Vec::with_capacity(h);
    for y in 0..h {
        let row_bytes = &values[y * w..(y + 1) * w];
        let mut runs = Vec::new();
        let mut start: Option<u32> = None;
        for (x, &v) in row_bytes.iter().enumerate() {
            match (v != 0, start) {
                (true, None) => start = Some(x as u32),
                (false, Some(s)) => {
                    runs.push((s, x as u32));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(s) = start {
            runs.push((s, width));
        }
        rows.push(runs);
    }
    Ok(ClipMask { width, height, rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_merge_equal_rows_and_scale_to_the_client() {
        let mask = ClipMask::new(4, 4, vec![vec![(0, 4)], vec![(0, 4)], vec![(2, 4)], vec![(2, 4)]]);
        assert_eq!(mask.rectangles((4, 4)), vec![(0, 0, 4, 2), (2, 2, 2, 2)]);
        assert_eq!(mask.rectangles((8, 8)), vec![(0, 0, 8, 4), (4, 4, 4, 4)]);
    }

    #[test]
    fn malformed_masks_do_not_panic() {
        for mask in [
            ClipMask::new(0, 1, vec![vec![(0, 0)]]),
            ClipMask::new(1, 0, vec![]),
            ClipMask::new(1, 2, vec![vec![(0, 1)]]),
            ClipMask::new(1, 1, vec![vec![(1, 0)]]),
        ] {
            assert!(mask.rectangles((1, 1)).is_empty());
        }
    }
}
