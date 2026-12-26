//! Text set in the embedded face with `epaint`, as the coverage the cards and the balloons are composed from.

use std::sync::Arc;

use epaint::text::{FontData, FontDefinitions, Fonts, TextOptions};
use epaint::{Color32, FontColorTransferFunction, FontFamily, FontId};
use openosaka_content::font::ROUNDED_500;

/// Coverage values of a rectangle, row after row.
pub(crate) struct Coverage {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) values: Vec<u8>,
}

impl Coverage {
    /// Raises each pixel to that of `source` placed at `left`, `top`; what falls outside is cut off.
    pub(crate) fn stamp(&mut self, source: &Self, left: i32, top: i32) {
        for y in 0..source.height {
            let Some(row) = usize::try_from(top + y as i32).ok().filter(|&row| row < self.height) else { continue };
            for x in 0..source.width {
                let Some(column) = usize::try_from(left + x as i32).ok().filter(|&column| column < self.width) else {
                    continue;
                };
                let at = row * self.width + column;
                self.values[at] = self.values[at].max(source.values[y * source.width + x]);
            }
        }
    }

    /// This picture at another size: each pixel is the mean of the area it covers here.
    pub(crate) fn resized(&self, width: usize, height: usize) -> Self {
        let across = area_weights(self.width, width);
        let down = area_weights(self.height, height);
        let mut values = Vec::with_capacity(width * height);
        for rows in &down {
            for columns in &across {
                let mut sum = 0.0;
                for &(y, row_weight) in rows {
                    for &(x, column_weight) in columns {
                        sum += f32::from(self.values[y * self.width + x]) * row_weight * column_weight;
                    }
                }
                values.push(sum.round().clamp(0.0, 255.0) as u8);
            }
        }
        Self { width, height, values }
    }
}

/// For each of `to` pixels along a side, the `from` pixels it covers and the share of each.
fn area_weights(from: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
    let step = from as f32 / to as f32;
    (0..to)
        .map(|at| {
            let (start, end) = (at as f32 * step, (at + 1) as f32 * step);
            (start as usize..from)
                .take_while(|&source| (source as f32) < end)
                .map(|source| (source, ((source + 1) as f32).min(end) - (source as f32).max(start)))
                .map(|(source, covered)| (source, covered / step))
                .collect()
        })
        .collect()
}

/// A rasterized line: its ink, and where that starts from the line's pen origin on the baseline, in font pixels.
pub(crate) struct Ink {
    pub(crate) coverage: Coverage,
    pub(crate) left: i32,
    pub(crate) top: i32,
}

/// The ink of `text` at an em of `size` pixels; `None` when it draws nothing.
pub(crate) fn rasterize(fonts: &mut Fonts, text: &str, size: f32) -> Option<Ink> {
    let font = FontId::new(size, FontFamily::Proportional);
    let galley = fonts.with_pixels_per_point(1.0).layout_no_wrap(text.to_owned(), font, Color32::WHITE);
    let row = &galley.rows.first()?.row;
    let glyphs: Vec<_> = row
        .glyphs
        .iter()
        .filter(|glyph| !glyph.uv_rect.is_nothing())
        .map(|glyph| {
            let corner = glyph.pos + glyph.uv_rect.offset;
            (glyph.uv_rect, corner.x.round() as i32, (corner.y - glyph.pos.y).round() as i32)
        })
        .collect();
    let size = |uv: &epaint::text::UvRect| (i32::from(uv.max[0] - uv.min[0]), i32::from(uv.max[1] - uv.min[1]));
    let left = glyphs.iter().map(|&(_, x, _)| x).min()?;
    let top = glyphs.iter().map(|&(_, _, y)| y).min()?;
    let right = glyphs.iter().map(|(uv, x, _)| x + size(uv).0).max()?;
    let bottom = glyphs.iter().map(|(uv, _, y)| y + size(uv).1).max()?;
    let (width, height) = ((right - left) as usize, (bottom - top) as usize);
    let mut coverage = Coverage { width, height, values: vec![0; width * height] };
    let atlas = fonts.texture_atlas().image();
    for (uv, x, y) in glyphs {
        let values = (uv.min[1]..uv.max[1])
            .flat_map(|row| (uv.min[0]..uv.max[0]).map(move |column| (usize::from(column), usize::from(row))))
            .map(|(column, row)| atlas.pixels()[row * atlas.resolution()[0] + column].a())
            .collect();
        let (glyph_width, glyph_height) = size(&uv);
        let glyph = Coverage { width: glyph_width as usize, height: glyph_height as usize, values };
        coverage.stamp(&glyph, x - left, y - top);
    }
    Some(Ink { coverage, left, top })
}

/// The fonts the composed textures are set in: the embedded face alone, rasterized without hinting or gamma.
pub(crate) fn fonts() -> Fonts {
    let mut definitions = FontDefinitions::empty();
    let name = "rounded-500".to_owned();
    definitions.font_data.insert(name.clone(), Arc::new(FontData::from_static(ROUNDED_500)));
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        definitions.families.insert(family, vec![name.clone()]);
    }
    let options = TextOptions {
        font_hinting: false,
        color_transfer_function: FontColorTransferFunction::Off,
        ..TextOptions::default()
    };
    Fonts::new(options, definitions)
}
