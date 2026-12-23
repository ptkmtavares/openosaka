//! Cuts the characters of the shop's prices out of the original's card images, into one atlas. The prices are set in
//! fonts that cannot be shipped, so the game writes them with these glyphs.

use crate::original::tga::TexturePixels;
use crate::{ImportError, Result, encode_lossless_rgba_no_mips};
use openosaka_content::contract::{CARD_SIZE, PRICE_GLYPHS, PRICE_ROWS, price_atlas_width};

/// Where each glyph of [`PRICE_GLYPHS`], in its order, is cut: the card and the first column of its ink.
/// Source: for each character, the bitmap most of the original's cards share.
const SOURCES: [(&str, u32); PRICE_GLYPHS.len()] = [
    ("TV_ITEM01_KOTATSU", 179),
    ("TV_ITEM01_KOTATSU", 113),
    ("TV_ITEM23_GLASSSTAR", 129),
    ("TV_ITEM14_MIMINEKO", 129),
    ("TV_ITEM11_CAPNURSE", 130),
    ("TV_ITEM01_KOTATSU", 131),
    ("TV_ITEM19_BURUBURU", 130),
    ("TV_ITEM07_LIGHTSAVER", 130),
    ("TV_ITEM01_KOTATSU", 160),
    ("TV_ITEM02_BODYBLADE", 130),
    ("TV_ITEM01_KOTATSU", 150),
    ("TV_ITEM01_KOTATSU", 220),
];

/// Bytes of one RGBA pixel.
const PIXEL: usize = 4;

/// The atlas as a lossless KTX2: white, with the coverage of each glyph as alpha. `card` decodes a card image by name.
pub(crate) fn price_atlas(mut card: impl FnMut(&str) -> Result<TexturePixels>) -> Result<Vec<u8>> {
    let [top, bottom] = PRICE_ROWS;
    let width = price_atlas_width();
    let height = bottom - top;
    let mut atlas = vec![0; (width * height) as usize * PIXEL];
    let mut left = 0;
    let mut decoded: Option<(&str, TexturePixels)> = None;
    for (glyph, (name, x)) in PRICE_GLYPHS.iter().zip(SOURCES) {
        if decoded.as_ref().is_none_or(|(held, _)| *held != name) {
            decoded = Some((name, card(name)?));
        }
        let Some((_, pixels)) = &decoded else { continue };
        if [pixels.width, pixels.height] != CARD_SIZE {
            return Err(ImportError::Format(format!("{name}: a card of {}x{}", pixels.width, pixels.height)));
        }
        let row_bytes = glyph.width as usize * PIXEL;
        for row in 0..height {
            let from = ((top + row) * pixels.width + x) as usize * PIXEL;
            let to = (row * width + left) as usize * PIXEL;
            atlas[to..to + row_bytes].copy_from_slice(&pixels.rgba[from..from + row_bytes]);
        }
        left += glyph.width;
    }
    encode_lossless_rgba_no_mips(width, height, &atlas)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_content::texture::decode_ktx2_rgba;

    #[test]
    fn each_glyph_is_cut_from_its_column_into_the_next_cell_of_the_atlas() {
        let [width, height] = CARD_SIZE;
        // Every pixel names its column and row, and every card has another blue.
        let atlas = price_atlas(|name| {
            let card = name.len() as u8;
            let rgba = (0..width * height).flat_map(|at| [(at % width) as u8, (at / width) as u8, card, 255]).collect();
            Ok(TexturePixels { width, height, rgba })
        })
        .unwrap();
        let atlas = decode_ktx2_rgba(&atlas).unwrap();
        assert_eq!([atlas.width, atlas.height], [price_atlas_width(), PRICE_ROWS[1] - PRICE_ROWS[0]]);
        let pixel = |x: u32, y: u32| &atlas.base_rgba()[(y * atlas.width + x) as usize * PIXEL..][..PIXEL];
        let mut left = 0;
        for (glyph, (name, x)) in PRICE_GLYPHS.iter().zip(SOURCES) {
            assert_eq!(pixel(left, 0), [x as u8, PRICE_ROWS[0] as u8, name.len() as u8, 255], "{}", glyph.ch);
            let last = [(x + glyph.width - 1) as u8, (PRICE_ROWS[1] - 1) as u8, name.len() as u8, 255];
            assert_eq!(pixel(left + glyph.width - 1, atlas.height - 1), last, "{}", glyph.ch);
            left += glyph.width;
        }
    }
}
