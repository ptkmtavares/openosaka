//! The PCM16 WAV that `mod export` and the sound starter write.

use super::reject;
use crate::Result;

/// Bytes of the `fmt ` chunk body of a plain PCM file.
const FMT_BYTES: u32 = 16;
/// The `fmt ` format tag of integer PCM.
const PCM: u16 = 1;
/// Bytes of one sample.
const SAMPLE_BYTES: u16 = 2;
/// Bytes of the `RIFF` body before the samples: `WAVE`, the `fmt ` chunk and the `data` chunk header.
const HEADER_BODY: u32 = 4 + 8 + FMT_BYTES + 8;

/// A canonical PCM16 WAV of the interleaved `samples`.
///
/// # Errors
///
/// The samples do not fit the 32-bit sizes of the format.
pub(super) fn pcm16(channels: u16, rate: u32, samples: &[i16]) -> Result<Vec<u8>> {
    let too_long = || reject("the sound is too long for a WAV file");
    let data = u32::try_from(samples.len())
        .ok()
        .and_then(|count| count.checked_mul(u32::from(SAMPLE_BYTES)))
        .ok_or_else(too_long)?;
    let riff = data.checked_add(HEADER_BODY).ok_or_else(too_long)?;
    let align = channels.checked_mul(SAMPLE_BYTES).ok_or_else(too_long)?;
    let byte_rate = rate.checked_mul(u32::from(align)).ok_or_else(too_long)?;
    let mut out = Vec::with_capacity(samples.len() * usize::from(SAMPLE_BYTES) + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&FMT_BYTES.to_le_bytes());
    out.extend_from_slice(&PCM.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&align.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_BYTES * 8).to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    out.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    Ok(out)
}
