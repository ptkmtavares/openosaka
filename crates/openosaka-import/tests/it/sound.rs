use ogg::PacketReader;
use openosaka_content::Member;
use openosaka_import::encode_opus;
use openosaka_testkit::original;

struct Decoded {
    channels: usize,
    pre_skip: usize,
    input_rate: u32,
    final_granule: u64,
    eos: bool,
    /// Interleaved samples with pre-skip removed and trimmed to the end granule.
    pcm: Vec<f32>,
}

fn decode(file: Vec<u8>) -> Decoded {
    let mut reader = PacketReader::new(std::io::Cursor::new(file));
    let head = reader.read_packet().expect("read").expect("head");
    assert_eq!(&head.data[..8], b"OpusHead");
    let channels = usize::from(head.data[9]);
    let pre_skip = usize::from(u16::from_le_bytes([head.data[10], head.data[11]]));
    let input_rate = u32::from_le_bytes([head.data[12], head.data[13], head.data[14], head.data[15]]);
    let tags = reader.read_packet().expect("read").expect("tags");
    assert_eq!(&tags.data[..8], b"OpusTags");
    let layout = if channels == 1 { opus::Channels::Mono } else { opus::Channels::Stereo };
    let mut decoder = opus::Decoder::new(48000, layout).expect("decoder");
    let mut pcm = Vec::new();
    let (mut final_granule, mut eos) = (0, false);
    let mut buf = vec![0f32; 960 * channels];
    while let Some(packet) = reader.read_packet().expect("read") {
        let n = decoder.decode_float(&packet.data, &mut buf, false).expect("decode");
        pcm.extend_from_slice(&buf[..n * channels]);
        final_granule = packet.absgp_page();
        eos = packet.last_in_stream();
    }
    let played = usize::try_from(final_granule).expect("granule") - pre_skip;
    pcm.drain(..pre_skip * channels);
    pcm.truncate(played * channels);
    Decoded { channels, pre_skip, input_rate, final_granule, eos, pcm }
}

fn members() -> Vec<Member> {
    openosaka_import::source::load_members(&original()).expect("load sound packs")
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn every_member_decodes_to_resampled_length() {
    let members = members();
    assert_eq!(members.len(), 25);
    let mut shortest = usize::MAX;
    for m in &members {
        let channels = usize::from(m.channels);
        let frames = m.samples.len() / channels;
        shortest = shortest.min(frames);
        let expected = (frames as f64 * 48000.0 / f64::from(m.sample_rate)).round() as usize;
        let started = std::time::Instant::now();
        let file = encode_opus(m).expect("encode");
        if m.name == "ED_MIX_MASTER" {
            eprintln!("ED_MIX_MASTER: {} bytes in {:?}", file.len(), started.elapsed());
        }
        let d = decode(file);
        assert!(d.eos, "{}: last page must be EOS", m.name);
        assert_eq!(d.channels, channels, "{}", m.name);
        assert_eq!(d.final_granule as usize, d.pre_skip + d.pcm.len() / channels, "{}", m.name);
        let got = d.pcm.len() / channels;
        assert!(got.abs_diff(expected) <= 1, "{}: {got} frames vs {expected}", m.name);
    }
    eprintln!("shortest member: {shortest} source frames");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn opus_head_declares_48k_and_source_channels() {
    for m in &members() {
        let d = decode(encode_opus(m).expect("encode"));
        assert_eq!(d.input_rate, 48000, "{}", m.name);
        assert_eq!(d.channels, usize::from(m.channels), "{}", m.name);
        assert!(d.pre_skip > 0, "{}", m.name);
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn encoding_is_deterministic() {
    let members = members();
    for m in members.iter().filter(|m| m.samples.len() < 200_000) {
        assert_eq!(encode_opus(m).expect("a"), encode_opus(m).expect("b"), "{}", m.name);
    }
}

#[test]
fn very_short_member_keeps_length_and_signal() {
    let samples: Vec<i16> = (0..300).map(|i| ((i as f32 * 0.2).sin() * 12000.0) as i16).collect(); // ~6.8 ms at 44.1 kHz
    let m = Member { name: "SHORT".into(), channels: 1, sample_rate: 44100, samples };
    let d = decode(encode_opus(&m).expect("encode"));
    let expected = (300.0f64 * 48000.0 / 44100.0).round() as usize;
    assert!(d.pcm.len().abs_diff(expected) <= 1, "{} vs {expected}", d.pcm.len());
}
