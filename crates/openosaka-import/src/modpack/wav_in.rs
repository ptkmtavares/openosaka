//! Strict RIFF/WAVE reader for mod sounds. It takes only what it fully understands, with every offset and size checked
//! before use (a header with sample rate 0, a scan for `RIFF` past offset 0 or a second `fmt ` is refused):
//!
//! - `RIFF` + size + `WAVE` at offset 0 (the RIFF size field is not trusted), then a bounds-checked walk of the chunks;
//! - exactly one `fmt ` and one `data` chunk (either order); every other chunk (`LIST`, `fact`, `cue `, ...) is skipped;
//! - format tag 1 (PCM, 8/16/24/32 bit), 3 (IEEE float, 32 bit) or 0xFFFE (extensible) wrapping one of those, with the
//!   standard KSDATAFORMAT sub-format GUID; 1 or 2 channels; a rate of 1..=192 000 Hz; `block_align` consistent;
//! - a chunk (the `data` one included) that runs past the end of the file means a truncated file;
//! - the duration cap is checked from `data`'s size before any sample is converted.

use super::reject;
use super::sound_in::{Pcm, check_rate, too_long, too_long_error};
use crate::Result;
use crate::model::U32_BYTES;

const TAG_PCM: u16 = 1;
const TAG_FLOAT: u16 = 3;
const TAG_EXTENSIBLE: u16 = 0xFFFE;
/// The tail of the KSDATAFORMAT sub-format GUIDs: `{tag}-0000-0010-8000-00AA00389B71`.
const GUID_TAIL: [u8; 14] = [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71];
/// RIFF header length: `RIFF`, the size field, and `WAVE`.
const RIFF_HEADER_LEN: usize = 12;
/// Chunk header length: a four-byte id followed by a little-endian u32 size.
const CHUNK_HEADER_LEN: usize = 8;
/// Offset of a chunk's size field, right after its id.
const CHUNK_SIZE_AT: usize = 4;
/// Byte width of the little-endian u16 fields read by `u16_at`.
const U16_BYTES: usize = 2;
/// `fmt ` body offsets (WAVEFORMATEX): format tag, channel count, sample rate, block alignment, bits per sample.
const FMT_TAG_AT: usize = 0;
const FMT_CHANNELS_AT: usize = 2;
const FMT_RATE_AT: usize = 4;
const FMT_BLOCK_ALIGN_AT: usize = 12;
const FMT_BITS_AT: usize = 14;
/// Extensible `fmt ` (WAVEFORMATEXTENSIBLE): the 16-byte sub-format GUID starts here, after cbSize, valid bits and channel mask.
const FMT_SUBFORMAT_AT: usize = 24;
const GUID_LEN: usize = 16;
/// Bits in a byte, used to turn a bit depth into bytes per sample.
const BITS_PER_BYTE: u16 = 8;
/// Largest channel count accepted: the sound pipeline supports mono and stereo only.
const MAX_CHANNELS: u16 = 2;
/// Scale from float samples in [-1, 1] to i16; it is i16::MAX, so 1.0 maps to the largest sample.
const I16_MAX_SCALE: f32 = 32767.0;
/// Midpoint of unsigned 8-bit WAV samples (128 is silence), removed before the shift to 16 bits.
const U8_MIDPOINT: i16 = 128;

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at.checked_add(U16_BYTES)?)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(U32_BYTES)?)?.try_into().ok()?))
}

struct Format {
    float: bool,
    channels: u16,
    rate: u32,
    bits: u16,
}

impl Format {
    fn parse(body: &[u8]) -> Result<Self> {
        let short = || reject("corrupt WAV: `fmt ` chunk is too short");
        let mut tag = u16_at(body, FMT_TAG_AT).ok_or_else(short)?;
        let channels = u16_at(body, FMT_CHANNELS_AT).ok_or_else(short)?;
        let rate = u32_at(body, FMT_RATE_AT).ok_or_else(short)?;
        let block_align = u16_at(body, FMT_BLOCK_ALIGN_AT).ok_or_else(short)?;
        let bits = u16_at(body, FMT_BITS_AT).ok_or_else(short)?;
        if tag == TAG_EXTENSIBLE {
            // cbSize, valid bits, channel mask, then the sub-format GUID whose first two bytes are the real tag.
            let guid = body
                .get(FMT_SUBFORMAT_AT..FMT_SUBFORMAT_AT + GUID_LEN)
                .ok_or_else(|| reject("corrupt WAV: extensible `fmt ` chunk is too short"))?;
            if guid[2..] != GUID_TAIL {
                return Err(reject("unknown extensible WAV subformat: only PCM and IEEE float are supported"));
            }
            tag = u16::from_le_bytes([guid[0], guid[1]]);
        }
        if channels == 0 || channels > MAX_CHANNELS {
            return Err(reject(format!("{channels} channels: only mono and stereo are supported")));
        }
        check_rate(rate)?;
        let float = match (tag, bits) {
            (TAG_PCM, 8 | 16 | 24 | 32) => false,
            (TAG_FLOAT, 32) => true,
            _ => {
                return Err(reject(format!(
                    "unsupported WAV format (tag {tag}, {bits} bits): use PCM with 8, 16, 24, or 32 bits, or 32-bit float"
                )));
            }
        };
        if usize::from(block_align) != usize::from(channels) * usize::from(bits / BITS_PER_BYTE) {
            return Err(reject("corrupt WAV: block alignment does not match the channel count and bit depth"));
        }
        Ok(Self { float, channels, rate, bits })
    }

    fn frame_bytes(&self) -> usize {
        usize::from(self.channels) * usize::from(self.bits / BITS_PER_BYTE)
    }
}

/// Decodes a whole WAV file to interleaved PCM16.
pub(super) fn parse_wav(bytes: &[u8]) -> Result<Pcm> {
    if bytes.len() < RIFF_HEADER_LEN || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(reject("not a WAV file: `RIFF`/`WAVE` must appear at the start of the file"));
    }
    let (mut format, mut data): (Option<Format>, Option<(&[u8], usize)>) = (None, None);
    let mut pos = RIFF_HEADER_LEN;
    while pos < bytes.len() {
        let id = bytes.get(pos..pos + 4);
        let size = u32_at(bytes, pos.saturating_add(CHUNK_SIZE_AT));
        let (Some(id), Some(size)) = (id, size) else {
            return Err(reject("truncated WAV: chunk header is cut off"));
        };
        let body = pos + CHUNK_HEADER_LEN;
        let end = body.checked_add(size as usize).filter(|&end| end <= bytes.len());
        let name = String::from_utf8_lossy(id).into_owned();
        let Some(end) = end else {
            // A `data` chunk that runs past the end is a truncated file, but its declared size is still checked
            // against the duration cap below (which needs the `fmt ` chunk, so the error comes after the walk).
            if id == b"data" && data.is_none() {
                data = Some((&bytes[body..], size as usize));
                break;
            }
            return Err(reject(format!(
                "truncated WAV: `{name}` chunk declares {size} bytes, but the file ends early"
            )));
        };
        let chunk = &bytes[body..end];
        match id {
            b"fmt " => {
                if format.is_some() {
                    return Err(reject("corrupt WAV: more than one `fmt ` chunk"));
                }
                format = Some(Format::parse(chunk)?);
            }
            b"data" => {
                if data.is_some() {
                    return Err(reject("corrupt WAV: more than one `data` chunk"));
                }
                data = Some((chunk, chunk.len()));
            }
            _ => {}
        }
        // Chunks are padded to an even size; the pad of the last one may be missing.
        pos = end + (size as usize & 1);
    }
    let format = format.ok_or_else(|| reject("corrupt WAV: missing `fmt ` chunk"))?;
    let (data, declared) = data.ok_or_else(|| reject("corrupt WAV: missing `data` chunk"))?;
    let frame = format.frame_bytes();
    let declared_frames = (declared / frame) as u64;
    if too_long(declared_frames, format.rate) {
        return Err(too_long_error(declared_frames, format.rate));
    }
    if data.len() < declared {
        return Err(reject(format!(
            "truncated WAV: `data` declares {declared} bytes, but only {} are present",
            data.len()
        )));
    }
    if data.len() % frame != 0 {
        return Err(reject("corrupt WAV: `data` length is not a whole number of frames"));
    }
    Ok(Pcm { channels: format.channels, rate: format.rate, samples: to_i16(&format, data) })
}

/// `data` converted to PCM16 (the high 16 bits of wider integers; floats clamped to [-1, 1]).
fn to_i16(format: &Format, data: &[u8]) -> Vec<i16> {
    let width = usize::from(format.bits / BITS_PER_BYTE);
    data.chunks_exact(width)
        .map(|sample| match (format.float, width) {
            (true, _) => {
                let value = f32::from_le_bytes([sample[0], sample[1], sample[2], sample[3]]);
                if value.is_nan() { 0 } else { (value.clamp(-1.0, 1.0) * I16_MAX_SCALE).round() as i16 }
            }
            (false, 1) => (i16::from(sample[0]) - U8_MIDPOINT) << 8,
            (false, 2) => i16::from_le_bytes([sample[0], sample[1]]),
            (false, 3) => i16::from_le_bytes([sample[1], sample[2]]),
            _ => i16::from_le_bytes([sample[2], sample[3]]),
        })
        .collect()
}
