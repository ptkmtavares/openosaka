//! Keyed item states and the persisted progression view. The native save codec (`native_save`) and the importer's
//! reader of the original `tsu_han.dat` produce and consume these; the simulation consumes them without depending
//! on either.

/// Original key bytes, borrowed without guessing the Windows ANSI code page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKey<'a> {
    /// Single-byte key in the ANSI code page, compared up to its first NUL.
    Ansi(&'a [u8]),
    /// UTF-16 little-endian key bytes; never matches an ANSI name.
    Utf16Le(&'a [u8]),
}

impl ItemKey<'_> {
    /// Source ANSI C-string comparison: key bytes end at the first NUL. UTF-16 keys never match;
    /// no conversion is invented.
    pub fn matches_ansi_cstr(self, name: &[u8]) -> bool {
        match self {
            ItemKey::Ansi(bytes) => {
                let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
                &bytes[..end] == name
            }
            ItemKey::Utf16Le(_) => false,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
/// A keyed item and its status word.
pub struct SavedItem<'a> {
    /// Key that identifies the item.
    pub key: ItemKey<'a>,
    /// Original status word. Loader activates on 1 and enables on nonzero.
    pub status: u32,
}

/// A mod's durable counter as a native save keeps it. The original's saves have none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedCounter<'a> {
    /// The counter's name, `<mod>:<slug>`: printable ASCII.
    pub name: &'a str,
    /// Its value, never 0: a counter at 0 has no record.
    pub value: u32,
    /// The calendar date of its last change as `year * 10000 + month * 100 + day`, which a counter that resets each
    /// day compares with the date.
    pub day: u32,
}

/// Persisted progression shared by original and native saves: committed camera words
/// (scalar then targetXYZ), balance, keyed item states and the counters of the mods.
#[derive(Debug, Clone, Copy)]
pub struct ProgressView<'a> {
    /// Committed camera words: scalar, then target X, Y and Z.
    pub camera_words: [u32; 4],
    /// Balance counter.
    pub balance: u32,
    /// Keyed item states.
    pub items: &'a [SavedItem<'a>],
    /// The counters of the mods that are not 0.
    pub counters: &'a [SavedCounter<'a>],
}
