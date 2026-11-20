//! Native Osaka profile v1 (`OPENOSV\0`): little-endian envelope with CRC-32/ISO-HDLC
//! (corruption detection, not authentication). Structural validation only; registry
//! completeness and derived camera math belong to the runtime.
use crate::save::{ItemKey, ProgressView, SavedItem};
use std::fmt;

const MAGIC: &[u8; 8] = b"OPENOSV\0";
const SCHEMA: u32 = 1;
const HEADER: usize = 20;
/// Maximum number of saved items in one native save.
pub const MAX_ITEMS: usize = 255;
const MAX_KEY: usize = 255;
const FIXED_PAYLOAD: usize = 24;
/// 20 header + 24 fixed + 255 * (1 + 255 + 4).
pub const MAX_FILE_SIZE: usize = HEADER + FIXED_PAYLOAD + MAX_ITEMS * (1 + MAX_KEY + 4);

/// Category of a malformed native save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultKind {
    /// Input ended before the field was complete.
    Truncated,
    /// A length or count is out of range.
    InvalidLength,
    /// Payload bytes are malformed or fail a check.
    InvalidPayload,
    /// Recognised but not representable in a native save.
    Unsupported,
}

#[derive(Debug, PartialEq, Eq)]
/// Errors from reading a native save.
pub enum NativeSaveError {
    /// Well-formed envelope naming a schema this build does not implement.
    UnsupportedVersion(u32),
    /// Malformed envelope or payload, with its location.
    Invalid {
        /// Byte offset where the fault was found.
        offset: usize,
        /// Failure category.
        kind: FaultKind,
        /// Name of the field that failed.
        field: &'static str,
    },
}

impl fmt::Display for NativeSaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion(version) => write!(f, "unsupported native save version {version}"),
            Self::Invalid { offset, kind, field } => write!(f, "{kind:?} at +0x{offset:x}: {field}"),
        }
    }
}

impl std::error::Error for NativeSaveError {}

#[derive(Debug, PartialEq, Eq)]
/// Decoded native save: camera words, balance and saved items.
pub struct NativeSave<'a> {
    /// Four camera words, checked by `check_words`.
    pub camera_words: [u32; 4],
    /// Player balance.
    pub balance: u32,
    /// Saved inventory items in source order.
    pub items: Vec<SavedItem<'a>>,
}

impl NativeSave<'_> {
    /// Read-only view of the save's progress data.
    pub fn progress(&self) -> ProgressView<'_> {
        ProgressView { camera_words: self.camera_words, balance: self.balance, items: &self.items }
    }
}

fn invalid(offset: usize, kind: FaultKind, field: &'static str) -> NativeSaveError {
    NativeSaveError::Invalid { offset, kind, field }
}

/// Forward reader over the payload; its errors carry the offset in the whole file (`base` + position).
struct Cursor<'a> {
    reader: openosaka_core::bytes::ByteReader<'a>,
    base: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8], base: usize) -> Self {
        Self { reader: openosaka_core::bytes::ByteReader::new(bytes), base }
    }

    fn remaining(&self) -> usize {
        self.reader.remaining()
    }

    fn offset(&self) -> usize {
        self.base + self.reader.position()
    }

    fn fault(&self, kind: FaultKind, field: &'static str) -> NativeSaveError {
        invalid(self.offset(), kind, field)
    }

    fn take(&mut self, count: usize, field: &'static str) -> Result<&'a [u8], NativeSaveError> {
        self.reader.take(count).ok_or_else(|| self.fault(FaultKind::Truncated, field))
    }

    fn u32(&mut self, field: &'static str) -> Result<u32, NativeSaveError> {
        self.reader.u32_le().ok_or_else(|| self.fault(FaultKind::Truncated, field))
    }

    fn finish(&self) -> Result<(), NativeSaveError> {
        if self.reader.finish() { Ok(()) } else { Err(self.fault(FaultKind::InvalidLength, "unconsumed payload")) }
    }
}

/// Reflected CRC-32 polynomial used by the native profile envelope (CRC-32/ISO-HDLC).
const CRC_POLYNOMIAL: u32 = 0xEDB8_8320;
const CRC_TABLE: [u32; 256] = crc_table();

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut index = 0;
    while index < 256 {
        let mut crc = index as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ CRC_POLYNOMIAL } else { crc >> 1 };
            bit += 1;
        }
        table[index] = crc;
        index += 1;
    }
    table
}

fn crc32(chunks: [&[u8]; 2]) -> u32 {
    let mut crc = !0u32;
    for byte in chunks.into_iter().flatten() {
        crc = CRC_TABLE[((crc ^ u32::from(*byte)) & 0xff) as usize] ^ (crc >> 8);
    }
    !crc
}

fn check_words(words: &[u32; 4]) -> Result<(), NativeSaveError> {
    if words.iter().any(|word| !f32::from_bits(*word).is_finite()) {
        return Err(invalid(0, FaultKind::InvalidPayload, "non-finite camera word"));
    }
    Ok(())
}

/// Exact registry-key bytes: 1..=255 printable ASCII. NUL/control bytes are rejected so a
/// native key can never be confused with a legacy C-string prefix.
fn check_key(key: &[u8], offset: usize) -> Result<(), NativeSaveError> {
    if key.is_empty() || key.len() > MAX_KEY {
        return Err(invalid(offset, FaultKind::InvalidLength, "item key length"));
    }
    if !key.iter().all(|byte| (b' '..=b'~').contains(byte)) {
        return Err(invalid(offset, FaultKind::InvalidPayload, "non-printable-ASCII item key"));
    }
    Ok(())
}

fn check_status(status: u32, offset: usize) -> Result<(), NativeSaveError> {
    if status > 2 {
        return Err(invalid(offset, FaultKind::InvalidPayload, "item status"));
    }
    Ok(())
}

/// Parses and validates a native save: envelope, checksum, then payload.
pub fn parse_native_save(bytes: &[u8]) -> Result<NativeSave<'_>, NativeSaveError> {
    // Magic + schema first: a recognisable future schema is reported as such whatever its size.
    if bytes.len() < 12 {
        return Err(invalid(bytes.len(), FaultKind::Truncated, "native header"));
    }
    if &bytes[..8] != MAGIC {
        return Err(invalid(0, FaultKind::InvalidPayload, "native magic"));
    }
    let word = |at: usize| {
        let b = &bytes[at..at + 4];
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    };
    let schema = word(8);
    if schema != SCHEMA {
        return Err(NativeSaveError::UnsupportedVersion(schema));
    }
    if bytes.len() > MAX_FILE_SIZE {
        return Err(invalid(MAX_FILE_SIZE, FaultKind::InvalidLength, "native save size"));
    }
    if bytes.len() < HEADER {
        return Err(invalid(bytes.len(), FaultKind::Truncated, "native header"));
    }
    let length = word(12) as usize;
    if length != bytes.len() - HEADER {
        return Err(invalid(12, FaultKind::InvalidLength, "native payload length"));
    }
    if crc32([&bytes[8..16], &bytes[HEADER..]]) != word(16) {
        return Err(invalid(16, FaultKind::InvalidPayload, "native checksum"));
    }

    let mut reader = Cursor::new(&bytes[HEADER..], HEADER);
    let mut camera_words = [0u32; 4];
    for slot in &mut camera_words {
        *slot = reader.u32("camera word")?;
    }
    check_words(&camera_words)?;
    let balance = reader.u32("balance")?;
    let count = reader.u32("item count")? as usize;
    if count > MAX_ITEMS || count > reader.remaining() / 6 {
        return Err(reader.fault(FaultKind::InvalidLength, "item count"));
    }
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        let at = reader.offset();
        let length = reader.take(1, "item key length")?[0] as usize;
        let key = reader.take(length, "item key")?;
        check_key(key, at)?;
        let status = reader.u32("item status")?;
        check_status(status, at)?;
        // <=255 items: quadratic duplicate scan is bounded and allocation-free.
        if items.iter().any(|prev: &SavedItem| prev.key == ItemKey::Ansi(key)) {
            return Err(invalid(at, FaultKind::InvalidPayload, "duplicate item key"));
        }
        items.push(SavedItem { key: ItemKey::Ansi(key), status });
    }
    reader.finish()?;
    Ok(NativeSave { camera_words, balance, items })
}

/// Encodes after full validation; records are emitted sorted by key bytes (canonical order).
pub fn encode_native_save(progress: &ProgressView<'_>) -> Result<Vec<u8>, NativeSaveError> {
    check_words(&progress.camera_words)?;
    let items = progress.items;
    if items.len() > MAX_ITEMS {
        return Err(invalid(0, FaultKind::InvalidLength, "item count"));
    }
    let mut payload = FIXED_PAYLOAD;
    let mut order = [0u8; MAX_ITEMS];
    for (index, item) in items.iter().enumerate() {
        let ItemKey::Ansi(key) = item.key else {
            return Err(invalid(0, FaultKind::Unsupported, "UTF-16 item key"));
        };
        check_key(key, 0)?;
        check_status(item.status, 0)?;
        payload += 5 + key.len();
        order[index] = index as u8;
    }
    let order = &mut order[..items.len()];
    let bytes_of = |index: u8| match items[index as usize].key {
        ItemKey::Ansi(key) | ItemKey::Utf16Le(key) => key,
    };
    order.sort_unstable_by_key(|index| bytes_of(*index));
    if order.windows(2).any(|pair| bytes_of(pair[0]) == bytes_of(pair[1])) {
        return Err(invalid(0, FaultKind::InvalidPayload, "duplicate item key"));
    }

    let mut out = Vec::with_capacity(HEADER + payload);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&SCHEMA.to_le_bytes());
    out.extend_from_slice(&(payload as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    for word in progress.camera_words {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(&progress.balance.to_le_bytes());
    out.extend_from_slice(&(items.len() as u32).to_le_bytes());
    for index in order.iter() {
        let key = bytes_of(*index);
        out.push(key.len() as u8);
        out.extend_from_slice(key);
        out.extend_from_slice(&items[*index as usize].status.to_le_bytes());
    }
    let crc = crc32([&out[8..16], &out[HEADER..]]);
    out[16..20].copy_from_slice(&crc.to_le_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_up_to_255_items_in_native_save() {
        let keys: Vec<String> = (0..120).map(|i| format!("modItem_{i:03}")).collect();
        let items: Vec<SavedItem<'_>> = keys
            .iter()
            .enumerate()
            .map(|(i, k)| SavedItem { key: ItemKey::Ansi(k.as_bytes()), status: (i % 3) as u32 })
            .collect();
        let view = ProgressView { camera_words: [0x3f80_0000, 0, 0, 0], balance: 12_345, items: &items };
        let bytes = encode_native_save(&view).expect("encode 120 items");
        let parsed = parse_native_save(&bytes).expect("parse 120 items");
        assert_eq!(parsed.balance, 12_345);
        assert_eq!(parsed.items.len(), 120);
        assert_eq!(parsed.items, items);
    }
}
