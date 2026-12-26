//! The font the game ships: the shop's cards and the speech balloons are composed in it, and the menu sets its text in
//! it. What can be told of a text without drawing it is read from the font's own tables here.

/// M PLUS Rounded 1c Medium, subset to Latin, kana and the level 1 kanji (see `fonts/README.md`). The names on the
/// original's cards are this face.
pub const ROUNDED_500: &[u8] = include_bytes!("../fonts/rounded-500.ttf");

/// The first character of `text` that [`ROUNDED_500`] has no glyph for, which would draw as an empty box.
pub fn missing_glyph(text: &str) -> Option<char> {
    let map = character_map();
    text.chars().find(|&c| glyph(map, c).is_none())
}

/// The width of `text` set in [`ROUNDED_500`], in ems: the sum of its glyphs' advances, without kerning. A character
/// the font lacks adds nothing.
pub fn advance_width(text: &str) -> f32 {
    let (map, metrics) = (character_map(), table(b"hmtx"));
    let units = u16_at(table(b"head"), 18).unwrap_or(1).max(1);
    // Glyphs from this one on share its advance.
    let last = u16_at(table(b"hhea"), 34).unwrap_or(1).max(1) - 1;
    let sum: u32 = text
        .chars()
        .filter_map(|c| glyph(map, c))
        .filter_map(|glyph| u16_at(metrics, usize::from(glyph.min(last)) * 4))
        .map(u32::from)
        .sum();
    sum as f32 / f32::from(units)
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*bytes.get(at..)?.first_chunk()?))
}

/// The table `tag` of the font; empty when it has none.
fn table(tag: &[u8; 4]) -> &'static [u8] {
    let count = usize::from(u16_at(ROUNDED_500, 4).unwrap_or(0));
    (0..count)
        .map(|index| 12 + index * 16)
        .find(|&record| ROUNDED_500.get(record..record + 4) == Some(tag))
        .and_then(|record| {
            let start = u32_at(ROUNDED_500, record + 8)? as usize;
            ROUNDED_500.get(start..start + u32_at(ROUNDED_500, record + 12)? as usize)
        })
        .unwrap_or_default()
}

/// The `cmap` subtable of the Basic Multilingual Plane (format 4), which the shipped subset has; empty when it has none.
fn character_map() -> &'static [u8] {
    let cmap = table(b"cmap");
    let count = usize::from(u16_at(cmap, 2).unwrap_or(0));
    (0..count)
        .filter_map(|index| u32_at(cmap, 4 + index * 8 + 4))
        .filter_map(|offset| cmap.get(offset as usize..))
        .find(|subtable| u16_at(subtable, 0) == Some(4))
        .unwrap_or_default()
}

/// The glyph `map` gives `c`; `None` for the font's missing-glyph box.
fn glyph(map: &[u8], c: char) -> Option<u16> {
    let code = u16::try_from(u32::from(c)).ok()?;
    // Four arrays of `segments` entries: each segment's last code, after a padding word its first, what is added to a
    // code to get its glyph, and where its glyph list is.
    let segments = usize::from(u16_at(map, 6)?) / 2;
    let segment = (0..segments).find(|&at| u16_at(map, 14 + at * 2).is_some_and(|end| end >= code))?;
    let start = u16_at(map, 16 + (segments + segment) * 2)?;
    let delta = u16_at(map, 16 + (segments * 2 + segment) * 2)?;
    let offset_at = 16 + (segments * 3 + segment) * 2;
    let offset = usize::from(u16_at(map, offset_at)?);
    let glyph = match (code.checked_sub(start)?, offset) {
        (_, 0) => code.wrapping_add(delta),
        (into, offset) => match u16_at(map, offset_at + offset + usize::from(into) * 2)? {
            0 => 0,
            glyph => glyph.wrapping_add(delta),
        },
    };
    (glyph != 0).then_some(glyph)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The characters a mod writes with have glyphs, and one that would draw as a box is named.
    #[test]
    fn the_first_character_without_a_glyph_is_told() {
        let check = |text: &str, missing: Option<char>| assert_eq!(missing_glyph(text), missing, "{text}");
        check("Merry Christmas! ~ 100% (ok?)", None);
        check("メリークリスマス！ さーたーあんだぎー、大阪", None);
        check("é ü ß ★…“”", None);
        // A kanji of JIS level 2, an emoji and a Cyrillic letter are not in the subset.
        check("憂鬱", Some('鬱'));
        check("hi 🎄", Some('🎄'));
        check("да", Some('д'));
    }

    /// Kana and kanji are one em wide, Latin letters are their own width each.
    #[test]
    fn a_text_is_as_wide_as_its_glyphs_advance() {
        assert_eq!(advance_width("あいう漢"), 4.0);
        assert!(advance_width("iiii") < advance_width("WWWW"));
        assert!((advance_width("ab") - advance_width("a") - advance_width("b")).abs() < 1e-6);
        assert_eq!(advance_width(""), 0.0);
    }
}
