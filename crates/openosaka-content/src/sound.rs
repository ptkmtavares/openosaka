use crate::{ContentError, Result};
use ogg::PacketReader;
use std::io::Cursor;

/// Opus decoders output 48 kHz PCM (RFC 7845, section 5.1).
const OPUS_SAMPLE_RATE: u32 = 48_000;
/// Length of an `OpusHead` with channel mapping family 0 (RFC 7845, section 5.1).
const OPUS_HEAD_LEN: usize = 19;
/// Byte offset of the channel mapping family in an `OpusHead` packet (RFC 7845, section 5.1).
const OPUS_MAPPING_FAMILY_INDEX: usize = 18;
/// Maximum Opus packet duration (120 ms at 48 kHz), in PCM frames.
const MAX_PACKET_FRAMES: usize = 5760;
/// The capture pattern that opens every Ogg page (RFC 3533, section 6).
const OGG_CAPTURE: &[u8; 4] = b"OggS";
/// Offset of the stream structure version in an Ogg page header (RFC 3533, section 6); always 0.
const OGG_VERSION: usize = 4;
/// Offset of the header-type flags in an Ogg page header (RFC 3533, section 6).
const OGG_HEADER_TYPE: usize = 5;
/// The header-type flag of the last page of a logical stream (RFC 3533, section 6).
const OGG_END_OF_STREAM: u8 = 0x04;
/// Offset of the 64-bit granule position in an Ogg page header (RFC 3533, section 6).
const OGG_GRANULE_START: usize = 6;
/// Offset just past the granule position in an Ogg page header.
const OGG_GRANULE_END: usize = 14;
/// Largest accepted decoded length per sound: 10 minutes at 48 kHz, in frames per channel. A tiny Opus packet can
/// decode to 120 ms, so the decoded size is bounded here rather than by the file size.
pub const MAX_DECODED_FRAMES: usize = 10 * 60 * OPUS_SAMPLE_RATE as usize;

/// A named sound member with interleaved PCM16 samples for import and playback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Member name the sound was decoded from.
    pub name: String,
    /// Interleaved channel count.
    pub channels: u16,
    /// Sample rate in Hz (48000 for decoded Opus).
    pub sample_rate: u32,
    /// Interleaved PCM16 samples.
    pub samples: Vec<i16>,
}

/// Failure to read an original sound pack or its WAV members.
#[derive(Debug)]
pub enum AudioError {
    /// Pack file unreadable, wrong length, or span table not tiling the pack.
    Pack(String),
    /// A member is not strict RIFF/WAVE PCM16.
    Wav(String),
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pack(why) => write!(f, "audio pack: {why}"),
            Self::Wav(why) => write!(f, "audio member: {why}"),
        }
    }
}
impl std::error::Error for AudioError {}

/// Decodes an Opus sound member, bounded by [`MAX_DECODED_FRAMES`].
pub fn decode_opus_sound(name: &str, bytes: &[u8]) -> Result<Member> {
    decode_opus_sound_limited(name, bytes, MAX_DECODED_FRAMES)
}

struct OpusHead {
    channels: u16,
    layout: opus::Channels,
    pre_skip: usize,
}

impl OpusHead {
    fn parse(name: &str, data: &[u8]) -> Result<Self> {
        const VERSION: usize = 8;
        const CHANNELS: usize = 9;
        const PRE_SKIP: usize = 10;
        if data.len() < OPUS_HEAD_LEN || !data.starts_with(b"OpusHead") {
            return Err(ContentError::Format(format!("sound {name}: invalid OpusHead header")));
        }
        if data[VERSION] != 1 {
            return Err(ContentError::Format(format!("sound {name}: unsupported OpusHead version {}", data[VERSION])));
        }
        let (channels, layout) = match data[CHANNELS] {
            1 => (1, opus::Channels::Mono),
            2 => (2, opus::Channels::Stereo),
            n => return Err(ContentError::Format(format!("sound {name}: unsupported channel count {n}"))),
        };
        if data[OPUS_MAPPING_FAMILY_INDEX] != 0 {
            return Err(ContentError::Format(format!(
                "sound {name}: unsupported channel mapping family {}",
                data[OPUS_MAPPING_FAMILY_INDEX]
            )));
        }
        let pre_skip = usize::from(u16::from_le_bytes([data[PRE_SKIP], data[PRE_SKIP + 1]]));
        Ok(Self { channels, layout, pre_skip })
    }
}

fn decode_opus_sound_limited(name: &str, bytes: &[u8], max_frames: usize) -> Result<Member> {
    let mut reader = PacketReader::new(Cursor::new(bytes));

    let head = reader
        .read_packet()
        .map_err(|e| ContentError::Format(format!("sound {name}: ogg read OpusHead: {e}")))?
        .ok_or_else(|| ContentError::Format(format!("sound {name}: empty ogg stream")))?;

    let head = OpusHead::parse(name, &head.data)?;

    let tags = reader
        .read_packet()
        .map_err(|e| ContentError::Format(format!("sound {name}: ogg read OpusTags: {e}")))?
        .ok_or_else(|| ContentError::Format(format!("sound {name}: missing OpusTags packet")))?;
    if !tags.data.starts_with(b"OpusTags") {
        return Err(ContentError::Format(format!("sound {name}: invalid OpusTags packet")));
    }
    decode_packets(name, bytes, max_frames, reader, head)
}

fn decode_packets(
    name: &str,
    bytes: &[u8],
    max_frames: usize,
    mut reader: PacketReader<Cursor<&[u8]>>,
    head: OpusHead,
) -> Result<Member> {
    let OpusHead { channels, layout, pre_skip } = head;

    let mut decoder = opus::Decoder::new(OPUS_SAMPLE_RATE, layout)
        .map_err(|e| ContentError::Format(format!("sound {name}: opus decoder init: {e}")))?;

    let ch = usize::from(channels);
    // A granule is untrusted: limit the initial reservation and let genuine long streams grow as decoded.
    let announced = announced_frames(bytes).map_or(0, |frames| frames.min(max_frames).min(OPUS_SAMPLE_RATE as usize));
    let mut pcm: Vec<i16> = Vec::with_capacity((announced + MAX_PACKET_FRAMES) * ch);
    let mut buf = vec![0i16; MAX_PACKET_FRAMES * ch];
    let mut decoded_frames = 0usize;
    // The pre-skip samples still to drop from the start of the output.
    let mut skip = pre_skip * ch;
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
        if decoded_frames + frames > max_frames {
            return Err(ContentError::Format(format!("sound {name}: decodes to more than {max_frames} frames")));
        }
        decoded_frames += frames;
        let decoded = &buf[..frames * ch];
        let dropped = skip.min(decoded.len());
        skip -= dropped;
        pcm.extend_from_slice(&decoded[dropped..]);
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
    if decoded_frames < end_frames {
        return Err(ContentError::Format(format!(
            "sound {name}: decoded {decoded_frames} frames, fewer than final granule {end_frames}"
        )));
    }
    pcm.truncate(wanted_frames * ch);
    // The padding of the last packet is given back, so a long track holds only its samples.
    pcm.shrink_to_fit();

    Ok(Member { name: name.to_owned(), channels, sample_rate: OPUS_SAMPLE_RATE, samples: pcm })
}

/// Frames the last Ogg page of `bytes` announces, if it is an end-of-stream page (RFC 3533, section 6: the capture
/// pattern, the version and header-type bytes, then the 64-bit granule position). Only a capacity hint: a stream that
/// lies is still decoded and checked by its packets.
fn announced_frames(bytes: &[u8]) -> Option<usize> {
    let start = bytes.windows(OGG_CAPTURE.len()).rposition(|window| window == OGG_CAPTURE)?;
    let page = bytes.get(start..start + OGG_GRANULE_END)?;
    if page[OGG_VERSION] != 0 || page[OGG_HEADER_TYPE] & OGG_END_OF_STREAM == 0 {
        return None;
    }
    let granule = u64::from_le_bytes(page[OGG_GRANULE_START..OGG_GRANULE_END].try_into().ok()?);
    usize::try_from(granule).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ogg::{PacketWriteEndInfo, PacketWriter};

    /// A mono Ogg Opus stream of `packets` 20 ms silent packets (pre-skip 0).
    fn silence(packets: usize) -> Vec<u8> {
        silence_with(packets, 0)
    }

    /// [`silence`] whose header asks the decoder to drop `pre_skip` frames from the start.
    fn silence_with(packets: usize, pre_skip: u16) -> Vec<u8> {
        let mut encoder = opus::Encoder::new(OPUS_SAMPLE_RATE, opus::Channels::Mono, opus::Application::Audio).unwrap();
        let mut writer = PacketWriter::new(Vec::new());
        let mut head = b"OpusHead".to_vec();
        head.extend_from_slice(&[1, 1]);
        head.extend_from_slice(&pre_skip.to_le_bytes());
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
    fn malformed_opus_headers_are_rejected() {
        let mut valid = b"OpusHead".to_vec();
        valid.extend_from_slice(&[1, 1, 0, 0]);
        valid.extend_from_slice(&OPUS_SAMPLE_RATE.to_le_bytes());
        valid.extend_from_slice(&[0, 0, 0]);
        for (offset, value, expected) in [
            (0, b'X', "invalid OpusHead"),
            (8, 2, "unsupported OpusHead version"),
            (9, 3, "unsupported channel count"),
            (18, 1, "unsupported channel mapping family"),
        ] {
            let mut header = valid.clone();
            header[offset] = value;
            let mut writer = PacketWriter::new(Vec::new());
            writer.write_packet(header, 1, PacketWriteEndInfo::EndPage, 0).unwrap();
            let error = decode_opus_sound("bad", &writer.into_inner()).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
        let mut writer = PacketWriter::new(Vec::new());
        writer.write_packet(valid.clone(), 1, PacketWriteEndInfo::EndPage, 0).unwrap();
        let error = decode_opus_sound("bad", &writer.into_inner()).unwrap_err();
        assert!(error.to_string().contains("missing OpusTags"), "{error}");
        let mut writer = PacketWriter::new(Vec::new());
        writer.write_packet(valid, 1, PacketWriteEndInfo::EndPage, 0).unwrap();
        writer.write_packet(b"not tags".to_vec(), 1, PacketWriteEndInfo::EndStream, 0).unwrap();
        let error = decode_opus_sound("bad", &writer.into_inner()).unwrap_err();
        assert!(error.to_string().contains("invalid OpusTags"), "{error}");
    }

    #[test]
    fn malformed_opus_stream_end_is_rejected() {
        for (pre_skip, granule, eos, trailing, expected) in [
            (100, 50, true, false, "smaller than pre_skip"),
            (0, 2000, true, false, "fewer than final granule"),
            (0, 960, false, false, "missing EOS"),
            (0, 960, true, true, "trailing packet after EOS"),
        ] {
            let mut header = b"OpusHead".to_vec();
            header.extend_from_slice(&[1, 1]);
            header.extend_from_slice(&u16::to_le_bytes(pre_skip));
            header.extend_from_slice(&OPUS_SAMPLE_RATE.to_le_bytes());
            header.extend_from_slice(&[0, 0, 0]);
            let mut encoder =
                opus::Encoder::new(OPUS_SAMPLE_RATE, opus::Channels::Mono, opus::Application::Audio).unwrap();
            let packet = encoder.encode_vec(&[0i16; 960], 4000).unwrap();
            let mut writer = PacketWriter::new(Vec::new());
            writer.write_packet(header, 1, PacketWriteEndInfo::EndPage, 0).unwrap();
            writer.write_packet(b"OpusTags".to_vec(), 1, PacketWriteEndInfo::EndPage, 0).unwrap();
            let end = if eos { PacketWriteEndInfo::EndStream } else { PacketWriteEndInfo::EndPage };
            writer.write_packet(packet.clone(), 1, end, granule).unwrap();
            if trailing {
                writer.write_packet(packet, 1, PacketWriteEndInfo::EndStream, granule).unwrap();
            }
            let error = decode_opus_sound("bad", &writer.into_inner()).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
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
    fn the_pre_skip_is_dropped_from_the_start_and_the_announced_length_is_the_last_granule() {
        for pre_skip in [0, 312, 960, 1500] {
            let stream = silence_with(10, pre_skip);
            assert_eq!(announced_frames(&stream), Some(10 * 960), "pre-skip {pre_skip}");
            let sound = decode_opus_sound("skip", &stream).unwrap();
            assert_eq!(sound.samples.len(), 10 * 960 - usize::from(pre_skip), "pre-skip {pre_skip}");
            assert_eq!(sound.samples.capacity(), sound.samples.len(), "pre-skip {pre_skip}");
        }
    }

    #[test]
    fn a_stream_cut_before_its_last_page_announces_nothing() {
        let stream = silence(10);
        let last_page = stream.windows(OGG_CAPTURE.len()).rposition(|window| window == OGG_CAPTURE).unwrap();
        assert_eq!(announced_frames(&stream[..last_page]), None, "the page before it is not an end of stream");
        assert_eq!(announced_frames(b"no page here"), None);
    }
}
