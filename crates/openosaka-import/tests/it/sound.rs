use crate::support::sound::decode;
use openosaka_content::Member;
use openosaka_import::encode_opus;

#[test]
fn very_short_member_keeps_its_length() {
    let samples: Vec<i16> = (0..300).map(|i| ((i as f32 * 0.2).sin() * 12000.0) as i16).collect(); // ~6.8 ms at 44.1 kHz
    let m = Member { name: "SHORT".into(), channels: 1, sample_rate: 44100, samples };
    let d = decode(encode_opus(&m).expect("encode"));
    let expected = (300.0f64 * 48000.0 / 44100.0).round() as usize;
    assert!(d.pcm.len().abs_diff(expected) <= 1, "{} vs {expected}", d.pcm.len());
}

#[test]
fn synthetic_opus_streams_preserve_container_and_length_contracts() {
    for rate in [22_050, 44_100, 48_000] {
        for channels in [1u16, 2] {
            for frames in [1usize, 300, 997] {
                let samples = (0..frames)
                    .flat_map(|i| {
                        let sample = ((i as f32 * 0.2).sin() * 12_000.0) as i16;
                        std::iter::repeat_n(sample, usize::from(channels))
                    })
                    .collect();
                let member = Member { name: "SYNTHETIC".into(), channels, sample_rate: rate, samples };
                let encoded = encode_opus(&member).expect("encode");
                assert_eq!(encoded, encode_opus(&member).expect("encode again"));
                let decoded = decode(encoded);
                let label = format!("{rate} Hz, {channels} channels, {frames} frames");
                assert!(decoded.eos, "{label}");
                assert_eq!(decoded.input_rate, 48_000, "{label}");
                assert_eq!(decoded.channels, usize::from(channels), "{label}");
                assert!(decoded.pre_skip > 0, "{label}");
                let actual = decoded.pcm.len() / usize::from(channels);
                assert_eq!(decoded.final_granule as usize, decoded.pre_skip + actual, "{label}");
                let expected = (frames as f64 * 48_000.0 / f64::from(rate)).round() as usize;
                assert_eq!(actual, expected, "{label}: decoded frame count");
            }
        }
    }
}
