//! Source WAV members -> Ogg Opus at 48 kHz (64 kbps mono / 128 kbps stereo, 20 ms frames).
//!
//! The resampler's start-up delay is trimmed and its tail flushed (`process_all`), then the result is forced to
//! exactly `round(len * 48000 / rate)` frames. The Opus encoder's own look-ahead is declared as pre-skip in
//! `OpusHead`; the last page carries EOS and granule = pre-skip + resampled frames, so a player trims the padding.
//! The Ogg serial is derived from the member name and the tags carry only a fixed vendor string: output is deterministic.

use crate::{ImportError, Result};
use ogg::{PacketWriteEndInfo, PacketWriter};
use openosaka_content::Member;
use rubato::audioadapter_buffers::owned::InterleavedOwned;
use rubato::{Fft, FixedSync, Resampler};

/// Opus output rate, in samples per second, required by the runtime decoder.
pub(crate) const OPUS_RATE: u32 = 48_000;
/// 20 ms at 48 kHz, per channel.
const FRAME: usize = 960;
const VENDOR: &[u8] = b"openosaka-import";
/// Output buffer per Opus packet. Generous: one 20 ms packet at the 128 kbps cap is about 320 bytes.
const MAX_PACKET: usize = 4000;
/// Divisor that maps an i16 sample to the [-1, 1) range the resampler and encoder take (2^15).
const I16_FULL_SCALE: f32 = 32768.0;
/// Frames per FFT chunk of the resampler (our choice). Chunking only affects speed; the output is trimmed or padded
/// to the exact frame count afterwards.
const RESAMPLER_CHUNK_FRAMES: usize = 1024;
/// Most frames of one FFT output block the resampler may plan (our choice). A block is the chunk times the rate ratio, so
/// a 1 Hz sound asked for [`RESAMPLER_CHUNK_FRAMES`] would plan a 49-million-point FFT, over 2 GiB, from a header and a
/// few bytes. Rates under 750 Hz take a smaller chunk that keeps the block at this size; the rest keep their chunk.
const RESAMPLER_MAX_BLOCK_FRAMES: usize = 1 << 16;
/// Encoder bitrate for mono sounds (our choice).
const MONO_BITRATE: i32 = 64_000;
/// Encoder bitrate for stereo sounds (our choice, double the mono rate).
const STEREO_BITRATE: i32 = 128_000;
/// Bytes of the blake3 hash of the sound name used as the Ogg serial (read as a little-endian u32).
const SERIAL_BYTES: usize = 4;
/// `OpusHead` version byte (RFC 7845 section 5.1 defines version 1).
const OPUS_HEAD_VERSION: u8 = 1;
/// `OpusHead` output gain in Q7.8 dB. 0 leaves the decoded level unchanged.
const OUTPUT_GAIN_Q8: i16 = 0;
/// `OpusHead` channel mapping family 0: mono or stereo, the only layouts this encoder writes.
const MAPPING_FAMILY_MONO_STEREO: u8 = 0;
/// `OpusTags` user comment count: none, since the tags carry only the vendor string.
const USER_COMMENT_COUNT: u32 = 0;

fn encode_err(what: &str, e: impl std::fmt::Display) -> ImportError {
    ImportError::Encode(format!("{what}: {e}"))
}

/// Input frames per FFT chunk for sounds of `sample_rate`: [`RESAMPLER_CHUNK_FRAMES`], less when the output block would
/// pass [`RESAMPLER_MAX_BLOCK_FRAMES`].
fn chunk_frames(sample_rate: u32) -> usize {
    let block_limited = RESAMPLER_MAX_BLOCK_FRAMES * sample_rate as usize / OPUS_RATE as usize;
    block_limited.clamp(1, RESAMPLER_CHUNK_FRAMES)
}

/// Interleaved f32 samples resampled to exactly `round(frames * 48000 / rate)` frames per channel.
fn resample(channels: usize, sample_rate: u32, samples: &[i16]) -> Result<Vec<f32>> {
    let frames = samples.len() / channels;
    let input: Vec<f32> = samples.iter().map(|&s| f32::from(s) / I16_FULL_SCALE).collect();
    let target = (frames as u64 * u64::from(OPUS_RATE) + u64::from(sample_rate) / 2) / u64::from(sample_rate);
    let target = target as usize;
    if sample_rate == OPUS_RATE {
        return Ok(input);
    }
    if frames == 0 {
        return Ok(Vec::new());
    }
    let adapter = InterleavedOwned::new_from(input, channels, frames).map_err(|e| encode_err("resampler input", e))?;
    let mut resampler =
        Fft::<f32>::new(sample_rate as usize, OPUS_RATE as usize, chunk_frames(sample_rate), channels, FixedSync::Both)
            .map_err(|e| encode_err("resampler", e))?;
    let mut out = resampler.process_all(&adapter, frames, None).map_err(|e| encode_err("resample", e))?.take_data();
    out.resize(target * channels, 0.0);
    Ok(out)
}

/// Encodes one member as a complete Ogg Opus stream.
pub fn encode_opus(member: &Member) -> Result<Vec<u8>> {
    encode_opus_pcm(&member.name, member.channels, member.sample_rate, &member.samples)
}

/// Encodes interleaved PCM16 (`channels` 1 or 2) as a complete Ogg Opus stream at 48 kHz; `name` seeds the Ogg
/// serial and names the sound in errors.
pub(crate) fn encode_opus_pcm(name: &str, channels: u16, sample_rate: u32, samples: &[i16]) -> Result<Vec<u8>> {
    let (channels, layout, bitrate) = match channels {
        1 => (1usize, opus::Channels::Mono, MONO_BITRATE),
        2 => (2usize, opus::Channels::Stereo, STEREO_BITRATE),
        n => return Err(ImportError::Contract(format!("sound {name}: {n} channels (only mono/stereo supported)"))),
    };
    if sample_rate == 0 {
        return Err(ImportError::Format(format!("sound {name}: sample rate 0")));
    }
    if !samples.len().is_multiple_of(channels) {
        return Err(ImportError::Format(format!("sound {name}: incomplete interleaved PCM frame")));
    }
    let mut pcm = resample(channels, sample_rate, samples)?;
    let frames = pcm.len() / channels;

    let mut encoder =
        opus::Encoder::new(OPUS_RATE, layout, opus::Application::Audio).map_err(|e| encode_err("opus encoder", e))?;
    encoder.set_bitrate(opus::Bitrate::Bits(bitrate)).map_err(|e| encode_err("opus bitrate", e))?;
    let pre_skip = usize::try_from(encoder.get_lookahead().map_err(|e| encode_err("opus lookahead", e))?)
        .map_err(|_| ImportError::Encode("negative opus lookahead".into()))?;
    let pre_skip_field = u16::try_from(pre_skip).map_err(|_| ImportError::Encode("pre-skip exceeds u16".into()))?;

    // The encoder delays its output by `pre_skip`; pad the tail so the delayed end is flushed.
    let granule_end = (pre_skip + frames) as u64;
    pcm.resize((frames + pre_skip).next_multiple_of(FRAME) * channels, 0.0);

    let serial = u32::from_le_bytes(
        blake3::hash(name.as_bytes()).as_bytes()[..SERIAL_BYTES].try_into().unwrap_or([0; SERIAL_BYTES]),
    );
    let mut writer = PacketWriter::new(Vec::new());

    let mut head = b"OpusHead".to_vec();
    head.extend_from_slice(&[OPUS_HEAD_VERSION, channels as u8]);
    head.extend_from_slice(&pre_skip_field.to_le_bytes());
    head.extend_from_slice(&OPUS_RATE.to_le_bytes());
    head.extend_from_slice(&OUTPUT_GAIN_Q8.to_le_bytes());
    head.push(MAPPING_FAMILY_MONO_STEREO);
    writer.write_packet(head, serial, PacketWriteEndInfo::EndPage, 0)?;

    let mut tags = b"OpusTags".to_vec();
    tags.extend_from_slice(&(VENDOR.len() as u32).to_le_bytes());
    tags.extend_from_slice(VENDOR);
    tags.extend_from_slice(&USER_COMMENT_COUNT.to_le_bytes());
    writer.write_packet(tags, serial, PacketWriteEndInfo::EndPage, 0)?;

    let chunk = FRAME * channels;
    let count = pcm.len() / chunk;
    for (i, block) in pcm.chunks_exact(chunk).enumerate() {
        let packet = encoder.encode_vec_float(block, MAX_PACKET).map_err(|e| encode_err("opus encode", e))?;
        let (end, granule) = if i + 1 == count {
            (PacketWriteEndInfo::EndStream, granule_end)
        } else {
            (PacketWriteEndInfo::NormalPacket, ((i + 1) * FRAME) as u64)
        };
        writer.write_packet(packet, serial, end, granule)?;
    }
    Ok(writer.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_stereo_frame_is_rejected() {
        assert!(encode_opus_pcm("stereo", 2, 48_000, &[1, 2, 3]).is_err());
        assert!(encode_opus_pcm("stereo", 2, 48_000, &[1, 2]).is_ok());
    }
}
