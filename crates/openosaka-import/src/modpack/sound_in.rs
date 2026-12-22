//! Mod sound inputs (`.wav`, `.opus`) -> the Ogg Opus the runtime reads.
//!
//! `.wav` is read by this crate's own strict parser (`wav_in`), ends as PCM16 (mono or stereo only), is resampled to
//! 48 kHz and encoded exactly as the importer encodes the original's sounds (`encode_opus_pcm`: 64 kbps mono, 128 kbps
//! stereo). The extension must match the content, the sample rate is at most 192 kHz, a sound longer than the
//! runtime's cap (10 minutes) is refused from its header, and a WAV that ends before the frames it declares is
//! truncated. `.opus` is only validated and copied. The result is decoded again with the runtime's own Opus loader.
//! The conversion also reports how far a WAV stays flat at full scale, for the clipping warning (`levels`).

use super::wav_in::parse_wav;
use super::{levels::clipped_run, reject};
use crate::sound::{OPUS_RATE, encode_opus_pcm};
use crate::{ImportError, Result};
use openosaka_content::sound::{MAX_DECODED_FRAMES, decode_opus_sound};
use std::path::Path;

/// The runtime's sample rate; the duration cap is measured in frames at this rate.
const RUNTIME_RATE: u64 = OPUS_RATE as u64;
/// Seconds in a minute, to report the duration cap in minutes.
const SECONDS_PER_MINUTE: u64 = 60;

/// Interleaved PCM16 as decoded from a mod sound.
pub(super) struct Pcm {
    pub channels: u16,
    pub rate: u32,
    pub samples: Vec<i16>,
}

/// Converts the sound file `file` (format by its extension) to the Ogg Opus of the logical resource `logical`
/// (`sounds/<name>`, without extension).
pub fn convert_sound(logical: &str, file: &Path) -> Result<Vec<u8>> {
    let ext = file.extension().and_then(|ext| ext.to_str()).unwrap_or_default().to_ascii_lowercase();
    let bytes = openosaka_core::fs::read_bounded(file, super::model_in::MAX_INPUT)
        .map_err(|e| reject(format!("{}: {e}", file.display())))?;
    convert_sound_bytes(logical, &ext, bytes).map(|converted| converted.opus)
}

/// A converted sound.
pub(super) struct Converted {
    pub opus: Vec<u8>,
    /// The longest flat stretch of a WAV source at full scale, in samples; 0 for an `.opus` source.
    pub clipped: usize,
}

/// [`convert_sound`] on bytes already read; `ext` is lowercase, without the dot.
pub(super) fn convert_sound_bytes(logical: &str, ext: &str, bytes: Vec<u8>) -> Result<Converted> {
    let name = logical.strip_prefix("sounds/").unwrap_or(logical);
    if ext == "opus" {
        let sound = decode_opus_sound(name, &bytes).map_err(|e| reject(e.to_string()))?;
        if sound.samples.is_empty() {
            return Err(reject("sound contains no samples"));
        }
        return Ok(Converted { opus: bytes, clipped: 0 });
    }
    let pcm = decode_pcm(ext, &bytes)?;
    if pcm.samples.is_empty() {
        return Err(reject("sound contains no samples"));
    }
    let opus = encode_opus_pcm(name, pcm.channels, pcm.rate, &pcm.samples)?;
    decode_opus_sound(name, &opus)
        .map_err(|e| ImportError::Contract(format!("generated Opus failed the game loader's validation: {e}")))?;
    Ok(Converted { opus, clipped: clipped_run(pcm.channels, &pcm.samples) })
}

fn decode_pcm(ext: &str, bytes: &[u8]) -> Result<Pcm> {
    if ext != "wav" {
        return Err(reject(format!(
            "unsupported sound extension: .{ext} (accepted: .wav, .opus; convert the sound to WAV or Opus)"
        )));
    }
    parse_wav(bytes)
}

/// Highest sample rate accepted. The duration cap is in frames scaled to 48 kHz, so without this a tiny file could ask
/// for gigabytes of decoded PCM.
const MAX_SAMPLE_RATE: u32 = 192_000;

pub(super) fn check_rate(rate: u32) -> Result<()> {
    if rate == 0 || rate > MAX_SAMPLE_RATE {
        return Err(reject(format!("sample rate {rate} Hz: use a rate from 1 to {MAX_SAMPLE_RATE} Hz")));
    }
    Ok(())
}

/// More than the runtime's 10 minutes once at 48 kHz.
pub(super) fn too_long(frames: u64, rate: u32) -> bool {
    u128::from(frames) * u128::from(RUNTIME_RATE) > MAX_DECODED_FRAMES as u128 * u128::from(rate)
}

pub(super) fn too_long_error(frames: u64, rate: u32) -> ImportError {
    let minutes = MAX_DECODED_FRAMES as u64 / RUNTIME_RATE / SECONDS_PER_MINUTE;
    reject(format!("sound duration {:.1} s exceeds the {minutes}-minute limit", frames as f64 / f64::from(rate)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_duration_cap_is_ten_minutes_at_any_rate() {
        for rate in [1, 8_000, 44_100, 48_000, 96_000, MAX_SAMPLE_RATE] {
            let cap = 600 * u64::from(rate);
            assert!(!too_long(cap, rate), "ten minutes at {rate} Hz is the limit itself");
            assert!(too_long(cap + 1, rate), "one frame over ten minutes at {rate} Hz");
        }
    }
}
