//! The font the game ships: the shop's cards are composed in it, and the menu sets its text in it.

/// M PLUS Rounded 1c Medium, subset to Latin, kana and the level 1 kanji (see `fonts/README.md`). The names on the
/// original's cards are this face.
pub const ROUNDED_500: &[u8] = include_bytes!("../fonts/rounded-500.ttf");
