//! Strict RIFF/WAVE PCM16 member parser. Only `fmt ` and `data` are interpreted;
//! `cue ` and `LIST` are skipped (semantics UNKNOWN);
//! any other chunk is an error.
use openosaka_content::{AudioError, Member};

/// RIFF header length: `RIFF`, the size field, and `WAVE`; the chunk list starts here.
const RIFF_HEADER_LEN: usize = 12;
/// Chunk header length: a four-byte id followed by a little-endian u32 size.
const CHUNK_HEADER_LEN: usize = 8;
/// Offset of a chunk's size field, right after its id.
const CHUNK_SIZE_AT: usize = 4;
/// Length of a PCM `fmt ` body (WAVEFORMATEX without cbSize).
const PCM_FMT_LEN: usize = 16;
/// `fmt ` body offsets: format tag, channels, sample rate, byte rate, block alignment, bits per sample.
const FMT_TAG_AT: usize = 0;
const FMT_CHANNELS_AT: usize = 2;
const FMT_RATE_AT: usize = 4;
const FMT_BYTE_RATE_AT: usize = 8;
const FMT_BLOCK_ALIGN_AT: usize = 12;
const FMT_BITS_AT: usize = 14;
/// Format tag of uncompressed PCM.
const TAG_PCM: u16 = 1;
/// The only bit depth this reader accepts: 16-bit PCM.
const PCM16_BITS: u16 = 16;
/// Bytes per PCM16 sample; each decoded sample is one i16.
const SAMPLE_BYTES: usize = 2;

fn bad(name: &str, why: impl std::fmt::Display) -> AudioError {
    AudioError::Wav(format!("{name}: {why}"))
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Parses a RIFF/WAVE member, validating its header and chunk sizes.
pub fn parse_member(name: impl Into<String>, bytes: &[u8]) -> Result<Member, AudioError> {
    let name = name.into();
    if bytes.len() < RIFF_HEADER_LEN || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(bad(&name, "not a RIFF/WAVE container"));
    }
    if u32_at(bytes, CHUNK_SIZE_AT) as usize + CHUNK_HEADER_LEN != bytes.len() {
        return Err(bad(&name, "RIFF size does not match member span"));
    }
    let mut format: Option<(u16, u32)> = None;
    let mut data: Option<&[u8]> = None;
    let mut at = RIFF_HEADER_LEN;
    while at < bytes.len() {
        if bytes.len() - at < CHUNK_HEADER_LEN {
            return Err(bad(&name, "truncated chunk header"));
        }
        let id = &bytes[at..at + 4];
        let size = u32_at(bytes, at + CHUNK_SIZE_AT) as usize;
        let body = at + CHUNK_HEADER_LEN;
        let end = body
            .checked_add(size)
            .filter(|&end| end <= bytes.len())
            .ok_or_else(|| bad(&name, "chunk overruns member"))?;
        let body = &bytes[body..end];
        match id {
            b"fmt " => {
                if format.is_some() {
                    return Err(bad(&name, "duplicate fmt chunk"));
                }
                if body.len() != PCM_FMT_LEN {
                    return Err(bad(&name, "fmt chunk is not the 16-byte PCM form"));
                }
                let (tag, channels, rate, byte_rate, align, bits) = (
                    u16_at(body, FMT_TAG_AT),
                    u16_at(body, FMT_CHANNELS_AT),
                    u32_at(body, FMT_RATE_AT),
                    u32_at(body, FMT_BYTE_RATE_AT),
                    u16_at(body, FMT_BLOCK_ALIGN_AT),
                    u16_at(body, FMT_BITS_AT),
                );
                if tag != TAG_PCM || bits != PCM16_BITS {
                    return Err(bad(&name, format!("not PCM16 (tag {tag}, {bits} bits)")));
                }
                if channels == 0 || rate == 0 {
                    return Err(bad(&name, "zero channels or sample rate"));
                }
                // File-controlled fields: widen/check before multiplying so corrupt headers are errors.
                let consistent = u32::from(align) == u32::from(channels) * SAMPLE_BYTES as u32
                    && rate.checked_mul(u32::from(align)) == Some(byte_rate);
                if !consistent {
                    return Err(bad(&name, "inconsistent block align or byte rate"));
                }
                format = Some((channels, rate));
            }
            b"data" => {
                if format.is_none() {
                    return Err(bad(&name, "data chunk before fmt chunk"));
                }
                if data.is_some() {
                    return Err(bad(&name, "duplicate data chunk"));
                }
                data = Some(body);
            }
            b"cue " | b"LIST" => {}
            other => return Err(bad(&name, format!("unsupported chunk {:?}", String::from_utf8_lossy(other)))),
        }
        at = end + (size & 1);
    }
    if at != bytes.len() {
        return Err(bad(&name, "chunk padding overruns member"));
    }
    let (channels, sample_rate) = format.ok_or_else(|| bad(&name, "missing fmt chunk"))?;
    let data = data.ok_or_else(|| bad(&name, "missing data chunk"))?;
    if data.len() % (SAMPLE_BYTES * usize::from(channels)) != 0 {
        return Err(bad(&name, "data is not a whole number of frames"));
    }
    let samples = data.as_chunks::<SAMPLE_BYTES>().0.iter().map(|s| i16::from_le_bytes([s[0], s[1]])).collect();
    Ok(Member { name, channels, sample_rate, samples })
}

#[cfg(test)]
pub(crate) fn synthetic_wav(
    channels: u16,
    rate: u32,
    tag: u16,
    bits: u16,
    extra: &[(&[u8; 4], Vec<u8>)],
    samples: &[i16],
) -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
        out.extend_from_slice(id);
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        if body.len() & 1 == 1 {
            out.push(0);
        }
    }
    let align = channels * 2;
    let mut fmt = Vec::new();
    for v in [tag, channels] {
        fmt.extend_from_slice(&v.to_le_bytes());
    }
    fmt.extend_from_slice(&rate.to_le_bytes());
    fmt.extend_from_slice(&(rate * u32::from(align)).to_le_bytes());
    for v in [align, bits] {
        fmt.extend_from_slice(&v.to_le_bytes());
    }
    let mut body = b"WAVE".to_vec();
    chunk(&mut body, b"fmt ", &fmt);
    for (id, extra) in extra {
        chunk(&mut body, id, extra);
    }
    chunk(&mut body, b"data", &samples.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>());
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pcm16_and_ignores_cue_and_list() {
        let wav = synthetic_wav(2, 44100, 1, 16, &[(b"cue ", vec![1, 2, 3]), (b"LIST", vec![9; 5])], &[1, -2, 3, -4]);
        let member = parse_member("T", &wav).unwrap();
        assert_eq!((member.channels, member.sample_rate), (2, 44100));
        assert_eq!(member.samples, [1, -2, 3, -4]);
    }

    #[test]
    fn rejects_non_pcm16_unknown_chunks_and_truncation() {
        let float = synthetic_wav(1, 44100, 3, 16, &[], &[0, 0]);
        assert!(parse_member("T", &float).unwrap_err().to_string().contains("not PCM16"));
        let eight = synthetic_wav(1, 44100, 1, 8, &[], &[0, 0]);
        assert!(parse_member("T", &eight).unwrap_err().to_string().contains("not PCM16"));
        let fact = synthetic_wav(1, 44100, 1, 16, &[(b"fact", vec![0; 4])], &[0, 0]);
        assert!(parse_member("T", &fact).unwrap_err().to_string().contains("unsupported chunk"));
        let ok = synthetic_wav(1, 44100, 1, 16, &[], &[0, 0, 0]);
        assert!(parse_member("T", &ok[..ok.len() - 1]).is_err());
        assert!(parse_member("T", b"RIFX").is_err());
        let odd_frames = synthetic_wav(2, 44100, 1, 16, &[], &[0, 0, 0]);
        assert!(parse_member("T", &odd_frames).unwrap_err().to_string().contains("whole number of frames"));
        // Corrupt format fields must be errors, never overflow panics (fmt body starts at byte 20).
        let mono = synthetic_wav(1, 44100, 1, 16, &[], &[0, 0]);
        let mut wide = mono.clone();
        wide[22..24].copy_from_slice(&32768u16.to_le_bytes());
        assert!(parse_member("T", &wide).unwrap_err().to_string().contains("inconsistent"));
        let mut fast = mono;
        fast[24..28].copy_from_slice(&0x8000_0000u32.to_le_bytes());
        fast[28..32].copy_from_slice(&0u32.to_le_bytes());
        assert!(parse_member("T", &fast).unwrap_err().to_string().contains("inconsistent"));
    }
}
