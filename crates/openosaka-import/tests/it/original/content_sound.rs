//! Imported sounds against the original game.
use crate::support::base_content;
use openosaka_content::ContentStore;
use openosaka_testkit::original;

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn decodes_all_25_sounds_with_exact_preskip_and_eos_trim() {
    let store = ContentStore::open(&base_content()).expect("open base content");
    let listed = store.list_prefix("sounds/");
    assert_eq!(listed.len(), 25);

    let orig_members = openosaka_import::source::load_members(&original()).expect("load original sound members");
    assert_eq!(orig_members.len(), 25);
    assert!(orig_members.iter().any(|m| m.name == "ED_MIX_MASTER"), "ED_MIX_MASTER must be in original sound members");

    for orig in &orig_members {
        let dec = store.load_sound(orig.name.as_ref()).unwrap_or_else(|e| panic!("load_sound {}: {e}", orig.name));
        assert_eq!(dec.name, orig.name);
        assert_eq!(dec.sample_rate, 48_000, "{}", orig.name);
        assert!(matches!(dec.channels, 1 | 2), "{}: channels={}", orig.name, dec.channels);
        assert_eq!(dec.channels, orig.channels, "{}", orig.name);

        let ch = usize::from(dec.channels);
        assert_eq!(dec.samples.len() % ch, 0, "{}: non-integral frame count", orig.name);
        let decoded_frames = dec.samples.len() / ch;
        let source_frames = orig.samples.len() / usize::from(orig.channels);
        let expected_frames = ((source_frames as u64 * 48_000) / u64::from(orig.sample_rate)) as usize;
        assert!(
            decoded_frames.abs_diff(expected_frames) <= 1,
            "{}: decoded {decoded_frames} frames vs expected {expected_frames} (source {source_frames} @ {} Hz)",
            orig.name,
            orig.sample_rate
        );
    }
}
