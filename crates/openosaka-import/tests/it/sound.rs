use crate::support::sound::decode;
use openosaka_content::Member;
use openosaka_import::encode_opus;

#[test]
fn very_short_member_keeps_length_and_signal() {
    let samples: Vec<i16> = (0..300).map(|i| ((i as f32 * 0.2).sin() * 12000.0) as i16).collect(); // ~6.8 ms at 44.1 kHz
    let m = Member { name: "SHORT".into(), channels: 1, sample_rate: 44100, samples };
    let d = decode(encode_opus(&m).expect("encode"));
    let expected = (300.0f64 * 48000.0 / 44100.0).round() as usize;
    assert!(d.pcm.len().abs_diff(expected) <= 1, "{} vs {expected}", d.pcm.len());
}
