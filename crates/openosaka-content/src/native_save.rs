//! Native Osaka profile (`OPENOSV\0`): little-endian envelope with CRC-32/ISO-HDLC
//! (corruption detection, not authentication). Structural validation only; registry
//! completeness and derived camera math belong to the runtime.
//!
//! The payload holds the camera words, the balance and the item records. A save that holds the counters of a mod appends
//! them and is schema 2, so that a build that would drop them refuses it; one without is schema 1.
use crate::save::{ItemKey, ProgressView, SavedCounter, SavedItem};
use std::fmt;

/// Eight-byte signature identifying a native profile.
const MAGIC: &[u8; 8] = b"OPENOSV\0";
/// Schema of a save without counters.
const SCHEMA: u32 = 1;
/// Schema of a save with counters.
const SCHEMA_COUNTERS: u32 = 2;
/// Magic (8 bytes), schema (4), payload length (4) and checksum (4): enough to classify an oversized file.
pub const HEADER: usize = 20;
/// Maximum number of saved items in one native save.
pub const MAX_ITEMS: usize = 255;
/// Largest key representable by the record's one-byte length.
pub const MAX_KEY: usize = 255;
/// Maximum number of counters in one native save.
pub const MAX_COUNTERS: usize = 255;
/// A counter record needs a length byte, a nonempty name, a value and a day.
const MIN_COUNTER: usize = 1 + 1 + 4 + 4;
/// Four camera words, balance and item count.
const FIXED_PAYLOAD: usize = 24;
/// A record needs a length byte, a nonempty key and a status word.
const MIN_RECORD: usize = 1 + 1 + 4;
/// Largest item status accepted by the native profile.
const MAX_STATUS: u32 = 2;
/// 20 header + 24 fixed + 255 * (1 + 255 + 4), and 4 + 255 * (1 + 255 + 8) of counters.
pub const MAX_FILE_SIZE: usize =
    HEADER + FIXED_PAYLOAD + MAX_ITEMS * (1 + MAX_KEY + 4) + 4 + MAX_COUNTERS * (1 + MAX_KEY + 8);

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

impl fmt::Display for FaultKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Truncated => "truncated",
            Self::InvalidLength => "invalid length",
            Self::InvalidPayload => "invalid payload",
            Self::Unsupported => "unsupported",
        })
    }
}

/// Errors from reading a native save.
#[derive(Debug, PartialEq, Eq)]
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
    /// Input cannot be encoded as a native save.
    Rejected {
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
            Self::Invalid { offset, kind, field } => write!(f, "{kind} at +0x{offset:x}: {field}"),
            Self::Rejected { kind, field } => write!(f, "{kind}: {field}"),
        }
    }
}

impl std::error::Error for NativeSaveError {}

fn rejected(kind: FaultKind, field: &'static str) -> NativeSaveError {
    NativeSaveError::Rejected { kind, field }
}

fn reject_input(error: NativeSaveError) -> NativeSaveError {
    match error {
        NativeSaveError::Invalid { kind, field, .. } => rejected(kind, field),
        other => other,
    }
}

/// Decoded native save: camera words, balance, saved items and counters.
#[derive(Debug, PartialEq, Eq)]
pub struct NativeSave<'a> {
    /// Four camera words, checked by `check_words`.
    pub camera_words: [u32; 4],
    /// Player balance.
    pub balance: u32,
    /// Saved inventory items in source order.
    pub items: Vec<SavedItem<'a>>,
    /// The counters of the mods, in name order; empty in a schema 1 save.
    pub counters: Vec<SavedCounter<'a>>,
}

impl NativeSave<'_> {
    /// Read-only view of the save's progress data.
    pub fn progress(&self) -> ProgressView<'_> {
        ProgressView {
            camera_words: self.camera_words,
            balance: self.balance,
            items: &self.items,
            counters: &self.counters,
        }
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
        if self.reader.is_finished() { Ok(()) } else { Err(self.fault(FaultKind::InvalidLength, "unconsumed payload")) }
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

fn check_words(words: &[u32; 4], offset: usize) -> Result<(), NativeSaveError> {
    if let Some(index) = words.iter().position(|word| !f32::from_bits(*word).is_finite()) {
        return Err(invalid(offset + index * 4, FaultKind::InvalidPayload, "non-finite camera word"));
    }
    Ok(())
}

fn is_printable(key: &[u8]) -> bool {
    key.iter().all(|byte| (b' '..=b'~').contains(byte))
}

/// Whether a record can hold `key`: 1 to [`MAX_KEY`] printable ASCII bytes.
pub fn is_item_key(key: &[u8]) -> bool {
    !key.is_empty() && key.len() <= MAX_KEY && is_printable(key)
}

/// Exact registry-key bytes ([`is_item_key`]). NUL/control bytes are rejected so a
/// native key can never be confused with a legacy C-string prefix.
fn check_key(key: &[u8], offset: usize) -> Result<(), NativeSaveError> {
    if key.is_empty() || key.len() > MAX_KEY {
        return Err(invalid(offset, FaultKind::InvalidLength, "item key length"));
    }
    if !is_printable(key) {
        return Err(invalid(offset, FaultKind::InvalidPayload, "non-printable-ASCII item key"));
    }
    Ok(())
}

fn check_status(status: u32, offset: usize) -> Result<(), NativeSaveError> {
    if status > MAX_STATUS {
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
    if schema != SCHEMA && schema != SCHEMA_COUNTERS {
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
    check_words(&camera_words, HEADER)?;
    let balance = reader.u32("balance")?;
    let count = reader.u32("item count")? as usize;
    if count > MAX_ITEMS || count > reader.remaining() / MIN_RECORD {
        return Err(reader.fault(FaultKind::InvalidLength, "item count"));
    }
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        let at = reader.offset();
        let length = reader.take(1, "item key length")?[0] as usize;
        let key = reader.take(length, "item key")?;
        check_key(key, at)?;
        let status = reader.u32("item status")?;
        check_status(status, at + 1 + length)?;
        // <=255 items: quadratic duplicate scan is bounded and allocation-free.
        if items.iter().any(|prev: &SavedItem| prev.key == ItemKey::Ansi(key)) {
            return Err(invalid(at, FaultKind::InvalidPayload, "duplicate item key"));
        }
        items.push(SavedItem { key: ItemKey::Ansi(key), status });
    }
    let counters = if schema == SCHEMA_COUNTERS { parse_counters(&mut reader)? } else { Vec::new() };
    reader.finish()?;
    Ok(NativeSave { camera_words, balance, items, counters })
}

/// The counter records a schema 2 payload appends: a count, then each name, value and day, in name order.
fn parse_counters<'a>(reader: &mut Cursor<'a>) -> Result<Vec<SavedCounter<'a>>, NativeSaveError> {
    let count = reader.u32("counter count")? as usize;
    if count == 0 || count > MAX_COUNTERS || count > reader.remaining() / MIN_COUNTER {
        return Err(reader.fault(FaultKind::InvalidLength, "counter count"));
    }
    let mut counters: Vec<SavedCounter<'a>> = Vec::with_capacity(count);
    for _ in 0..count {
        let at = reader.offset();
        let length = reader.take(1, "counter name length")?[0] as usize;
        let name = reader.take(length, "counter name")?;
        check_key(name, at)?;
        // `check_key` admits printable ASCII only.
        let name = std::str::from_utf8(name).map_err(|_| invalid(at, FaultKind::InvalidPayload, "counter name"))?;
        let value = reader.u32("counter value")?;
        let day = reader.u32("counter day")?;
        if value == 0 || counters.last().is_some_and(|previous| previous.name >= name) {
            return Err(invalid(at, FaultKind::InvalidPayload, "counter record"));
        }
        counters.push(SavedCounter { name, value, day });
    }
    Ok(counters)
}

/// Encodes after full validation; records are emitted sorted by key bytes (canonical order).
pub fn encode_native_save(progress: &ProgressView<'_>) -> Result<Vec<u8>, NativeSaveError> {
    check_words(&progress.camera_words, 0).map_err(reject_input)?;
    let items = progress.items;
    if items.len() > MAX_ITEMS {
        return Err(rejected(FaultKind::InvalidLength, "item count"));
    }
    let mut payload = FIXED_PAYLOAD;
    let mut sorted = Vec::with_capacity(items.len());
    for item in items {
        let ItemKey::Ansi(key) = item.key else {
            return Err(rejected(FaultKind::Unsupported, "UTF-16 item key"));
        };
        check_key(key, 0).map_err(reject_input)?;
        check_status(item.status, 0).map_err(reject_input)?;
        payload += 5 + key.len();
        sorted.push((key, item.status));
    }
    sorted.sort_unstable_by_key(|(key, _)| *key);
    if sorted.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(rejected(FaultKind::InvalidPayload, "duplicate item key"));
    }

    if progress.counters.len() > MAX_COUNTERS {
        return Err(rejected(FaultKind::InvalidLength, "counter count"));
    }
    let mut counters = progress.counters.to_vec();
    counters.sort_unstable_by_key(|counter| counter.name);
    for counter in &counters {
        check_key(counter.name.as_bytes(), 0).map_err(reject_input)?;
        if counter.value == 0 {
            return Err(rejected(FaultKind::InvalidPayload, "counter value"));
        }
        payload += 9 + counter.name.len();
    }
    if counters.windows(2).any(|pair| pair[0].name == pair[1].name) {
        return Err(rejected(FaultKind::InvalidPayload, "duplicate counter name"));
    }
    let schema = if counters.is_empty() {
        SCHEMA
    } else {
        payload += 4;
        SCHEMA_COUNTERS
    };

    let mut out = Vec::with_capacity(HEADER + payload);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&schema.to_le_bytes());
    out.extend_from_slice(&(payload as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    for word in progress.camera_words {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(&progress.balance.to_le_bytes());
    out.extend_from_slice(&(items.len() as u32).to_le_bytes());
    for (key, status) in sorted {
        out.push(key.len() as u8);
        out.extend_from_slice(key);
        out.extend_from_slice(&status.to_le_bytes());
    }
    if !counters.is_empty() {
        out.extend_from_slice(&(counters.len() as u32).to_le_bytes());
        for counter in counters {
            out.push(counter.name.len() as u8);
            out.extend_from_slice(counter.name.as_bytes());
            out.extend_from_slice(&counter.value.to_le_bytes());
            out.extend_from_slice(&counter.day.to_le_bytes());
        }
    }
    let crc = crc32([&out[8..16], &out[HEADER..]]);
    out[16..20].copy_from_slice(&crc.to_le_bytes());
    Ok(out)
}
