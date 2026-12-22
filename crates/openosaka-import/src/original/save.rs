//! Original `tsu_han.dat` framing and keyed item-state archive.
//! Loader `0045a1e0`, dispatch `004597b0`, callback `0040d410`, actor `004450d0`,
//! map `00422990`, compact strings `004c9267`/`004c92be`.
//! Field semantics beyond the item map remain UNKNOWN and are preserved as raw words.
use super::{ErrorKind, FormatError, Reader};
use openosaka_content::save::{ItemKey, ProgressView, SavedItem};

/// Largest save preamble accepted by loader `0045a1e0`.
const MAX_SAVE_PREAMBLE: u32 = 0x10000;
/// Compact string length marker for a following 16-bit value. Source: `004c9267`/`004c92be`.
const COMPACT_LENGTH_U16: u8 = 0xff;
/// Compact string marker indicating Unicode. Source: `004c9267`/`004c92be`.
const COMPACT_UNICODE: u16 = 0xfffe;
/// Compact string length marker for a following 32-bit value. Source: `004c9267`/`004c92be`.
const COMPACT_LENGTH_U32: u16 = 0xffff;
/// Long compact-string marker indicating Unicode. Source: `004c9267`/`004c92be`.
const COMPACT_UNICODE_U32: u32 = u32::MAX;

#[derive(Debug, PartialEq, Eq)]
/// Decoded save file; read its progress through `progress`.
pub struct SaveFile<'a> {
    /// Leading dword; loader rejects values above `0x10000`, writer emits `0x10000`.
    pub preamble: u32,
    /// Four words read by `0040d410` (writer source: f32 `+2c8`, then `+2bc/+2c0/+2c4`).
    pub outer_state_words: [u32; 4],
    /// Dword handled by `00410db0` for actor embedded `+50`, field `+10`.
    pub actor_scalar_word: u32,
    /// Saved inventory items in source order.
    pub items: Vec<SavedItem<'a>>,
}

impl SaveFile<'_> {
    /// Balance is the actor scalar word (actor embedded `+50`, field `+10`).
    pub fn progress(&self) -> ProgressView<'_> {
        ProgressView {
            camera_words: self.outer_state_words,
            balance: self.actor_scalar_word,
            items: &self.items,
            counters: &[],
        }
    }
}

fn compact_length(reader: &mut Reader<'_>) -> Result<Option<usize>, FormatError> {
    let short = reader.take(1, "item key length")?[0];
    if short != COMPACT_LENGTH_U16 {
        return Ok(Some(short as usize));
    }
    let raw = reader.take(2, "item key length")?;
    let medium = u16::from_le_bytes([raw[0], raw[1]]);
    match medium {
        COMPACT_UNICODE => Ok(None),
        COMPACT_LENGTH_U32 => {
            let value = reader.u32("item key length")?;
            Ok(if value == COMPACT_UNICODE_U32 { None } else { Some(value as usize) })
        }
        value => Ok(Some(value as usize)),
    }
}

fn read_items<'a>(reader: &mut Reader<'a>) -> Result<Vec<SavedItem<'a>>, FormatError> {
    let count = reader.count(5, "item count")?;
    let mut items = Vec::new();
    items.try_reserve_exact(count).map_err(|_| reader.error(ErrorKind::InvalidLength, "item allocation"))?;
    for _ in 0..count {
        let (length, unicode) = match compact_length(reader)? {
            Some(length) => (length, false),
            None => (
                compact_length(reader)?
                    .ok_or_else(|| reader.error(ErrorKind::InvalidLength, "repeated Unicode marker"))?,
                true,
            ),
        };
        let byte_count = length
            .checked_mul(if unicode { 2 } else { 1 })
            .ok_or_else(|| reader.error(ErrorKind::InvalidLength, "item key extent"))?;
        let key_bytes = reader.take(byte_count, "item key")?;
        let key = if unicode { ItemKey::Utf16Le(key_bytes) } else { ItemKey::Ansi(key_bytes) };
        items.push(SavedItem { key, status: reader.u32("item status")? });
    }
    reader.finish()?;
    Ok(items)
}

/// Parses one complete registry table, preserving record order and status words.
/// Keys remain encoded bytes; no locale conversion is implied.
pub fn parse_item_states(bytes: &[u8]) -> Result<Vec<SavedItem<'_>>, FormatError> {
    read_items(&mut Reader::new(bytes, 0, None))
}

/// Parses a complete original save in loader order; trailing bytes are rejected.
pub fn parse_save(bytes: &[u8]) -> Result<SaveFile<'_>, FormatError> {
    let mut reader = Reader::new(bytes, 0, None);
    let preamble = reader.u32("save preamble")?;
    if preamble > MAX_SAVE_PREAMBLE {
        return Err(FormatError { offset: 0, tag: None, kind: ErrorKind::Unsupported, field: "save preamble" });
    }
    let mut outer_state_words = [0; 4];
    for word in &mut outer_state_words {
        *word = reader.u32("outer state")?;
    }
    let actor_scalar_word = reader.u32("actor scalar")?;
    Ok(SaveFile { preamble, outer_state_words, actor_scalar_word, items: read_items(&mut reader)? })
}
