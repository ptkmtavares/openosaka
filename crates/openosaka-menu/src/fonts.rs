//! The fonts of the menu, embedded and handed to egui as static bytes.
//!
//! Five subsets of OFL fonts (see the READMEs of `fonts/` here and in `openosaka-content`, which holds the weight 500
//! face): M PLUS Rounded 1c in four weights for text, and M PLUS 1
//! Code for the code line, numbers and micro labels. egui's own default fonts are not enabled, so these are the only
//! faces in the context.
//!
//! Only the weight 500 face holds the 2,965 level-1 kanji. The other faces keep Latin, kana and the kanji of the menu's
//! own labels, and every family ends with the weight 500 face, so a rare kanji in a bold name (a mod or a save) is drawn
//! in weight 500 instead of as a missing glyph.

use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};

/// The face every family falls back to for a glyph its own face lacks.
const FALLBACK: &str = "rounded-500";
/// The family of weight 700 text.
pub(crate) const BOLD: &str = "rounded-700";
/// The family of weight 800 text.
pub(crate) const EXTRA_BOLD: &str = "rounded-800";
/// The family of weight 900 text.
pub(crate) const BLACK: &str = "rounded-900";

/// Every face with the name its family uses; the Proportional family is weight 500, the Monospace one is the code
/// face.
const FACES: [(&str, &[u8]); 5] = [
    (FALLBACK, openosaka_content::font::ROUNDED_500),
    (BOLD, include_bytes!("../fonts/rounded-700.ttf")),
    (EXTRA_BOLD, include_bytes!("../fonts/rounded-800.ttf")),
    (BLACK, include_bytes!("../fonts/rounded-900.ttf")),
    ("code-700", include_bytes!("../fonts/code-700.ttf")),
];

/// The font set of the menu's context. The bytes are borrowed from the binary, not copied. The Proportional family is
/// weight 500; the others name their own face first and the weight 500 face second.
pub(crate) fn definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();
    for (name, bytes) in FACES {
        fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }
    fonts.families.insert(FontFamily::Proportional, vec![FALLBACK.to_owned()]);
    fonts.families.insert(FontFamily::Monospace, vec!["code-700".to_owned(), FALLBACK.to_owned()]);
    for name in [BOLD, EXTRA_BOLD, BLACK] {
        fonts.families.insert(FontFamily::Name(name.into()), vec![name.to_owned(), FALLBACK.to_owned()]);
    }
    fonts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_family_resolves_to_an_embedded_face() {
        let fonts = definitions();
        for (family, faces) in &fonts.families {
            assert!(!faces.is_empty(), "{family:?} has no face");
            for face in faces {
                assert!(fonts.font_data.contains_key(face), "{family:?} names the missing face {face}");
            }
        }
        assert_eq!(fonts.families.len(), 5);
    }

    #[test]
    fn a_kanji_outside_a_bold_face_is_drawn_by_the_fallback() {
        use egui::{FontId, epaint::text::TextOptions, text::Fonts};
        // 愛 is a level-1 kanji that no menu label uses: only the weight 500 face holds it.
        let mut fonts = Fonts::new(TextOptions::default(), definitions());
        let mut view = fonts.with_pixels_per_point(1.0);
        let bold = |name: &str| FontId::new(14.0, FontFamily::Name(name.into()));
        for name in [BOLD, EXTRA_BOLD, BLACK] {
            assert!(view.has_glyphs(&bold(name), "愛設定"), "{name}");
        }
        let mut own = definitions();
        own.families.insert(FontFamily::Name(BOLD.into()), vec![BOLD.to_owned()]);
        let mut fonts = Fonts::new(TextOptions::default(), own);
        let mut view = fonts.with_pixels_per_point(1.0);
        assert!(view.has_glyphs(&bold(BOLD), "設定"), "the labels of the menu are in the bold face itself");
        assert!(!view.has_glyph(&bold(BOLD), '愛'), "the bold face alone has no rare kanji");
    }

    #[test]
    fn every_family_but_the_proportional_one_falls_back_to_weight_500() {
        let fonts = definitions();
        for (family, faces) in &fonts.families {
            if *family != FontFamily::Proportional {
                assert_eq!(faces.last().map(String::as_str), Some(FALLBACK), "{family:?}");
            }
        }
    }
}
