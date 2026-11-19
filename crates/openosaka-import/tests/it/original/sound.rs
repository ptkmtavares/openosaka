//! Sound conversion against the sounds of the original game.
use crate::support::sound::decode;
use openosaka_content::Member;
use openosaka_import::encode_opus;
use openosaka_testkit::original;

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
