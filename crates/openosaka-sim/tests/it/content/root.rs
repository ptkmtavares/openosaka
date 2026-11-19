//! The root track of the imported clips against the root values the original's additive path read.
use openosaka_sim::walk::sample_chain;

use crate::support::imported::{osaka, store};

/// Natural blend capture: root track values read by the additive path equal the original HGA `osakaRoot` samples at
/// the integer clip frame (`trunc(cursor) mod frames`).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn root_tracks_are_source_samples_at_integer_frame() {
    let rest = |name: &str| osaka().transforms.iter().find(|t| t.name == name).unwrap().scalars;
    for (group, frame, t, ry) in [
        ("osakaWalk04", (484 % 60) as f32, [0u32, 0, 0xc06fc84d], 0u32),
        ("osakaChairDown00", 0.0, [0xc38ec09e, 0, 0], 0xbfb03fcd),
    ] {
        let clip = store().load_anim(group).unwrap();
        let chain = sample_chain(&clip, rest("osakaRoot"), rest("koshi"), frame).unwrap();
        assert_eq!([chain[0][0], chain[0][1], chain[0][2]].map(f32::to_bits), t, "{group}");
        assert_eq!(chain[0][4].to_bits(), ry, "{group}");
    }
}
