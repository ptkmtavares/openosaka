use crate::{ContentError, Result};
use ogg::PacketReader;
use std::io::Cursor;

const OPUS_SAMPLE_RATE: u32 = 48_000;
/// Fixed size of an `OpusHead` packet with channel mapping family 0 (RFC 7845, section 5.1). The minimum length
/// is the 19-byte identification header, which ends with the mapping family byte.
const OPUS_HEAD_LEN: usize = 19;
/// Byte offset of the channel mapping family in an `OpusHead` packet (RFC 7845, section 5.1).
const OPUS_MAPPING_FAMILY_INDEX: usize = 18;
/// Maximum Opus packet duration (120 ms at 48 kHz) in frames per channel.
const MAX_FRAME_SAMPLES: usize = 5760;
/// Largest accepted decoded length per sound: 10 minutes at 48 kHz, in frames per channel. A tiny Opus packet can
/// decode to 120 ms, so the decoded size is bounded here rather than by the file size.
pub const MAX_DECODED_FRAMES: usize = 10 * 60 * OPUS_SAMPLE_RATE as usize;

/// Decoded 48 kHz PCM audio clip (`samples` interleaved by `channels`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedSound {
    /// Member name the sound was decoded from.
    pub name: String,
    /// Interleaved channel count.
    pub channels: u16,
    /// Sample rate in Hz (48000 for decoded Opus).
    pub sample_rate: u32,
    /// Interleaved PCM16 samples.
    pub samples: Vec<i16>,
}

/// One sound member of the content: interleaved little-endian PCM16 samples (what the playback engine buffers and the
/// importer encodes).
#[derive(Debug)]
pub struct Member {
    /// Member name, as the cue tables spell it.
    pub name: String,
    /// Interleaved channel count.
    pub channels: u16,
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// Interleaved PCM16 samples.
    pub samples: Vec<i16>,
}

/// Failure to load sound members or open the audio output.
#[derive(Debug)]
pub enum AudioError {
    /// Pack file unreadable, wrong length, or span table not tiling the pack.
    Pack(String),
    /// A member is not strict RIFF/WAVE PCM16.
    Wav(String),
    /// A cue or music member required by the source tables was not supplied.
    MissingMember(&'static str),
    /// No output device could be opened; each failed attempt was printed.
    Device,
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pack(why) => write!(f, "audio pack: {why}"),
            Self::Wav(why) => write!(f, "audio member: {why}"),
            Self::MissingMember(name) => write!(f, "audio member {name} required by the source cue table is absent"),
            Self::Device => write!(f, "no audio output could be opened"),
        }
    }
}
impl std::error::Error for AudioError {}

/// Decodes an Opus sound member, bounded by [`MAX_DECODED_FRAMES`].
pub fn decode_opus_sound(name: &str, bytes: &[u8]) -> Result<DecodedSound> {
    decode_opus_sound_limited(name, bytes, MAX_DECODED_FRAMES)
}

fn decode_opus_sound_limited(name: &str, bytes: &[u8], max_frames: usize) -> Result<DecodedSound> {
    let mut reader = PacketReader::new(Cursor::new(bytes));

    let head = reader
        .read_packet()
        .map_err(|e| ContentError::Format(format!("sound {name}: ogg read OpusHead: {e}")))?
        .ok_or_else(|| ContentError::Format(format!("sound {name}: empty ogg stream")))?;

    if head.data.len() < OPUS_HEAD_LEN || &head.data[..8] != b"OpusHead" {
        return Err(ContentError::Format(format!("sound {name}: invalid OpusHead header")));
    }
    if head.data[8] != 1 {
        return Err(ContentError::Format(format!("sound {name}: unsupported OpusHead version {}", head.data[8])));
    }
    let (channels, layout) = match head.data[9] {
        1 => (1u16, opus::Channels::Mono),
        2 => (2u16, opus::Channels::Stereo),
        n => {
            return Err(ContentError::Format(format!("sound {name}: unsupported channel count {n}")));
        }
    };
    let pre_skip = usize::from(u16::from_le_bytes([head.data[10], head.data[11]]));
    if head.data[OPUS_MAPPING_FAMILY_INDEX] != 0 {
        return Err(ContentError::Format(format!(
            "sound {name}: unsupported channel mapping family {}",
            head.data[OPUS_MAPPING_FAMILY_INDEX]
        )));
    }

    let tags = reader
        .read_packet()
        .map_err(|e| ContentError::Format(format!("sound {name}: ogg read OpusTags: {e}")))?
        .ok_or_else(|| ContentError::Format(format!("sound {name}: missing OpusTags packet")))?;
    if tags.data.len() < 8 || &tags.data[..8] != b"OpusTags" {
        return Err(ContentError::Format(format!("sound {name}: invalid OpusTags packet")));
    }

    let mut decoder = opus::Decoder::new(OPUS_SAMPLE_RATE, layout)
        .map_err(|e| ContentError::Format(format!("sound {name}: opus decoder init: {e}")))?;

    let ch = usize::from(channels);
    let mut pcm: Vec<i16> = Vec::new();
    let mut buf = vec![0i16; MAX_FRAME_SAMPLES * ch];
    let mut final_granule: Option<u64> = None;
    let mut saw_eos = false;

    while let Some(packet) =
        reader.read_packet().map_err(|e| ContentError::Format(format!("sound {name}: ogg packet read: {e}")))?
    {
        if saw_eos {
            return Err(ContentError::Format(format!("sound {name}: trailing packet after EOS page")));
        }
        let frames = decoder
            .decode(&packet.data, &mut buf, false)
            .map_err(|e| ContentError::Format(format!("sound {name}: opus decode: {e}")))?;
        if pcm.len() / ch + frames > max_frames {
            return Err(ContentError::Format(format!("sound {name}: decodes to more than {max_frames} frames")));
        }
        pcm.extend_from_slice(&buf[..frames * ch]);
        if packet.last_in_stream() && packet.last_in_page() {
            final_granule = Some(packet.absgp_page());
            saw_eos = true;
        }
    }

    let end_granule =
        final_granule.ok_or_else(|| ContentError::Format(format!("sound {name}: ogg stream missing EOS page")))?;
    let end_frames = usize::try_from(end_granule)
        .map_err(|_| ContentError::Format(format!("sound {name}: final granule overflow")))?;
    let Some(wanted_frames) = end_frames.checked_sub(pre_skip) else {
        return Err(ContentError::Format(format!(
            "sound {name}: final granule {end_frames} is smaller than pre_skip {pre_skip}"
        )));
    };
    let decoded_frames = pcm.len() / ch;
    if decoded_frames < end_frames {
        return Err(ContentError::Format(format!(
            "sound {name}: decoded {decoded_frames} frames, fewer than final granule {end_frames}"
        )));
    }
    pcm.drain(..pre_skip * ch);
    pcm.truncate(wanted_frames * ch);
    // The packets were appended with doubling growth: give the slack back, so a long track holds only its samples.
    pcm.shrink_to_fit();

    Ok(DecodedSound { name: name.to_owned(), channels, sample_rate: OPUS_SAMPLE_RATE, samples: pcm })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ogg::{PacketWriteEndInfo, PacketWriter};

    /// A mono Ogg Opus stream of `packets` 20 ms silent packets (pre-skip 0).
    fn silence(packets: usize) -> Vec<u8> {
        let mut encoder = opus::Encoder::new(OPUS_SAMPLE_RATE, opus::Channels::Mono, opus::Application::Audio).unwrap();
        let mut writer = PacketWriter::new(Vec::new());
        let mut head = b"OpusHead".to_vec();
        head.extend_from_slice(&[1, 1, 0, 0]);
        head.extend_from_slice(&OPUS_SAMPLE_RATE.to_le_bytes());
        head.extend_from_slice(&[0, 0, 0]);
        writer.write_packet(head, 1, PacketWriteEndInfo::EndPage, 0).unwrap();
        let mut tags = b"OpusTags".to_vec();
        tags.extend_from_slice(&[0; 8]);
        writer.write_packet(tags, 1, PacketWriteEndInfo::EndPage, 0).unwrap();
        for i in 0..packets {
            let packet = encoder.encode_vec(&[0i16; 960], 4000).unwrap();
            let end = if i + 1 == packets { PacketWriteEndInfo::EndStream } else { PacketWriteEndInfo::NormalPacket };
            writer.write_packet(packet, 1, end, ((i + 1) * 960) as u64).unwrap();
        }
        writer.into_inner()
    }

    #[test]
    fn decoding_stops_at_the_frame_cap() {
        let stream = silence(5);
        assert_eq!(decode_opus_sound("ok", &stream).unwrap().samples.len(), 5 * 960);
        assert_eq!(decode_opus_sound_limited("ok", &stream, 5 * 960).unwrap().samples.len(), 5 * 960);
        let error = decode_opus_sound_limited("long", &stream, 5 * 960 - 1).unwrap_err();
        assert!(error.to_string().contains("more than 4799 frames"), "{error}");
    }

    #[test]
    fn a_decoded_sound_holds_no_spare_capacity() {
        // 100 packets: the doubling growth of the decode buffer alone would stop at 960 * 128 samples.
        let sound = decode_opus_sound("exact", &silence(100)).unwrap();
        assert_eq!(sound.samples.len(), 100 * 960);
        assert_eq!(sound.samples.capacity(), sound.samples.len());
    }

    #[test]
    fn the_cap_is_ten_minutes_at_48_khz() {
        assert_eq!(MAX_DECODED_FRAMES, 28_800_000);
    }
}
