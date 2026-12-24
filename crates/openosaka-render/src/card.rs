//! A card of written lines on the TV shop's name plate: the lines, set in the embedded font, and the item's price,
//! written with the glyphs cut from the original's cards. It is composed into one texture when the offered card changes.

use std::sync::Arc;

use epaint::text::{FontData, FontDefinitions, Fonts, TextOptions};
use epaint::{Color32, FontColorTransferFunction, FontFamily, FontId};
use openosaka_content::TextureLevels;
use openosaka_content::contract::{
    CARD_SIZE, CARD_TEXTURE, PRICE_GLYPHS, PRICE_GLYPHS_TEXTURE, PRICE_ROWS, PRICE_YEN_LEFT, price_atlas_width,
};
use openosaka_content::font::ROUNDED_500;
use openosaka_scene::PreparedCard;
use openosaka_scene::scene::SceneAssets;

use crate::RenderError;
use crate::resources::GpuTexture;

/// Size the names are rasterized at, in font pixels, before they are reduced to their place on the card.
const RASTER_SIZE: f32 = 96.0;
/// Size of a line, in card pixels.
const LINE_SIZE: f32 = 19.0;
/// Left column of a line.
const LINE_LEFT: u32 = 10;
/// Baselines of the lines: of a single line, and of two.
const BASELINES: [&[u32]; 2] = [&[39], &[28, 49]];
/// Columns kept free between a line and the price.
const PRICE_MARGIN: u32 = 4;
/// Bytes of one RGBA pixel.
const PIXEL: usize = 4;

/// Coverage values of a rectangle, row after row.
struct Coverage {
    width: usize,
    height: usize,
    values: Vec<u8>,
}

impl Coverage {
    /// Raises each pixel to that of `source` placed at `left`, `top`; what falls outside is cut off.
    fn stamp(&mut self, source: &Self, left: i32, top: i32) {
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
    fn resized(&self, width: usize, height: usize) -> Self {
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
struct Ink {
    coverage: Coverage,
    left: i32,
    top: i32,
}

/// The ink of `text` at [`RASTER_SIZE`]; `None` when it draws nothing.
fn rasterize(fonts: &mut Fonts, text: &str) -> Option<Ink> {
    let font = FontId::new(RASTER_SIZE, FontFamily::Proportional);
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

/// The fonts a card's names are set in: the embedded face alone, rasterized without hinting or gamma.
fn fonts() -> Fonts {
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

/// Writes `price` with `glyphs` (the coverage of the price atlas) and returns the first column it uses.
fn draw_price(card: &mut Coverage, glyphs: &[u8], price: u32) -> u32 {
    let [top, bottom] = PRICE_ROWS;
    let atlas_width = price_atlas_width() as usize;
    // The yen sign, then the digits from the last to the first, a comma after every third one.
    let mut digits = price;
    let mut count = 0;
    let characters = std::iter::once('円').chain(std::iter::from_fn(move || {
        if count > 0 && digits == 0 {
            return None;
        }
        if count % 4 == 3 {
            count += 1;
            return Some(',');
        }
        count += 1;
        let digit = digits % 10;
        digits /= 10;
        char::from_digit(digit, 10)
    }));
    // Tenths of a pixel: where the cell of the glyph to place starts.
    let mut cell = PRICE_YEN_LEFT as i32 * 10;
    let mut first = CARD_SIZE[0];
    for ch in characters {
        let mut atlas_left = 0;
        let Some(glyph) = PRICE_GLYPHS.iter().find(|glyph| {
            let found = glyph.ch == ch;
            if !found {
                atlas_left += glyph.width as usize;
            }
            found
        }) else {
            continue;
        };
        cell -= glyph.advance as i32;
        let left = (cell + glyph.bearing as i32 + 5).div_euclid(10);
        let values = (0..(bottom - top) as usize)
            .flat_map(|row| &glyphs[row * atlas_width + atlas_left..][..glyph.width as usize])
            .copied()
            .collect();
        let cut = Coverage { width: glyph.width as usize, height: (bottom - top) as usize, values };
        card.stamp(&cut, left, top as i32);
        first = first.min(left.max(0) as u32);
    }
    first
}

/// Sets the lines of the name at [`LINE_SIZE`] left of the price, squeezed when they are longer than that room.
fn draw_lines(card: &mut Coverage, lines: &[String], price_left: u32) {
    let mut fonts = fonts();
    let baselines = BASELINES[usize::from(lines.len() > 1)];
    let at = |value: i32| (value as f32 * (LINE_SIZE / RASTER_SIZE)).round() as i32;
    for (line, &baseline) in lines.iter().zip(baselines) {
        let Some(ink) = rasterize(&mut fonts, line) else { continue };
        let across = (LINE_LEFT as i32 + at(ink.left)).max(0);
        let room = (price_left as i32 - across - PRICE_MARGIN as i32).max(1);
        let width = at(ink.coverage.width as i32).clamp(1, room) as usize;
        let height = at(ink.coverage.height as i32).max(1) as usize;
        card.stamp(&ink.coverage.resized(width, height), across, baseline as i32 + at(ink.top));
    }
}

/// The RGBA pixels of `card`: white, with the text as alpha. `glyphs` is the coverage of the price atlas.
pub(crate) fn compose(card: &PreparedCard<'_>, glyphs: &[u8]) -> Vec<u8> {
    let [width, height] = CARD_SIZE.map(|side| side as usize);
    let mut coverage = Coverage { width, height, values: vec![0; width * height] };
    let price_left = draw_price(&mut coverage, glyphs, card.price);
    draw_lines(&mut coverage, card.lines, price_left);
    let mut pixels = Vec::with_capacity(width * height * PIXEL);
    for alpha in coverage.values {
        pixels.extend_from_slice(&[255, 255, 255, alpha]);
    }
    pixels
}

/// The texture of the TV's name plate and what was composed into it.
pub(crate) struct CardTexture {
    /// Index of [`CARD_TEXTURE`] in the scene's textures.
    texture: usize,
    /// The coverage of the price atlas.
    glyphs: Vec<u8>,
    /// The lines and price on the texture now; `None` while it is as the content has it.
    shown: Option<(Vec<String>, u32)>,
}

impl CardTexture {
    /// The plate of a scene with `assets`; `None` when the scene loads no TV.
    pub(crate) fn new(assets: &SceneAssets) -> Result<Option<Self>, RenderError> {
        let find = |name: &str| assets.textures.iter().position(|texture| texture.name == name);
        let (Some(texture), Some(glyphs)) = (find(CARD_TEXTURE), find(PRICE_GLYPHS_TEXTURE)) else {
            return Ok(None);
        };
        let plate = &assets.textures[texture].image;
        let atlas = &assets.textures[glyphs].image;
        let atlas_size = [price_atlas_width(), PRICE_ROWS[1] - PRICE_ROWS[0]];
        if [plate.width, plate.height] != CARD_SIZE || [atlas.width, atlas.height] != atlas_size {
            return Err(RenderError(format!(
                "{CARD_TEXTURE} or {PRICE_GLYPHS_TEXTURE} has another size than the game composes: import the game again"
            )));
        }
        let decoded = atlas
            .decode(TextureLevels::Base)
            .map_err(|error| RenderError::context("decoding the price glyphs", error))?;
        let glyphs = decoded.base_rgba().as_chunks::<PIXEL>().0.iter().map(|pixel| pixel[3]).collect();
        Ok(Some(Self { texture, glyphs, shown: None }))
    }

    /// Composes `card` into the plate's texture, unless it is on it already.
    pub(crate) fn show(&mut self, queue: &wgpu::Queue, textures: &[Option<GpuTexture>], card: &PreparedCard<'_>) {
        if self.shown.as_ref().is_some_and(|(lines, price)| lines == card.lines && *price == card.price) {
            return;
        }
        // Not uploaded yet: no draw has named the plate.
        let Some(Some(texture)) = textures.get(self.texture) else { return };
        let [width, height] = CARD_SIZE;
        queue.write_texture(
            texture.texture().as_image_copy(),
            &compose(card, &self.glyphs),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * PIXEL as u32),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        self.shown = Some((card.lines.to_vec(), card.price));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An atlas with every glyph solid, so a price's ink shows where each cell starts.
    fn solid_glyphs() -> Vec<u8> {
        vec![255; (price_atlas_width() * (PRICE_ROWS[1] - PRICE_ROWS[0])) as usize]
    }

    fn columns(pixels: &[u8], rows: std::ops::Range<u32>) -> Vec<bool> {
        (0..CARD_SIZE[0])
            .map(|x| rows.clone().any(|y| pixels[((y * CARD_SIZE[0] + x) as usize) * PIXEL + 3] > 40))
            .collect()
    }

    fn span(columns: &[bool]) -> Option<(usize, usize)> {
        Some((columns.iter().position(|&on| on)?, columns.iter().rposition(|&on| on)?))
    }

    #[test]
    fn a_price_is_right_aligned_on_the_grid_of_the_original_cards() {
        let check = |price: u32, first: usize, gaps: usize| {
            let pixels = compose(&PreparedCard { lines: &[], price }, &solid_glyphs());
            let ink = columns(&pixels, PRICE_ROWS[0]..PRICE_ROWS[1]);
            assert_eq!(span(&ink), Some((first, 248)), "{price}");
            let breaks = ink[first..249].windows(2).filter(|pair| pair[0] && !pair[1]).count();
            assert!(breaks <= gaps, "{price}: {breaks} gaps");
        };
        // Where the first glyph of the original's cards of the same length starts: 8 or 9 columns in from its cell.
        check(0, 200, 1);
        check(350, 159, 3);
        check(9_800, 130, 5);
        check(15_800, 113, 6);
        // No original card has six digits: one more cell to the left.
        check(198_500, 92, 7);
    }

    #[test]
    fn a_line_stands_left_of_the_price_and_is_squeezed_to_its_room() {
        let span_of = |text: &str| {
            let lines = [text.to_owned()];
            let pixels = compose(&PreparedCard { lines: &lines, price: 15_800 }, &vec![0; solid_glyphs().len()]);
            span(&columns(&pixels, 0..CARD_SIZE[1])).unwrap()
        };
        // The price of five digits starts at column 113.
        let (first, last) = span_of("こたつ");
        assert!(first >= LINE_LEFT as usize && last < 80, "{first}..{last}");
        let (first, last) = span_of("とてもとてもながいなまえのどうぐ");
        assert!(first >= LINE_LEFT as usize && last >= 100 && last < 113 - PRICE_MARGIN as usize, "{first}..{last}");
    }
}
