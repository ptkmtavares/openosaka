//! The setter of the actor's objects on the imported clips, against the chains and root the original captured.
use openosaka_sim::walk::{capture_root, chain_matrix, sample_chain};

use crate::support::imported::{osaka, store};

/// Each object's stored construction chain `+18` equals the chain after its constructor applies its own group at time
/// 0 (`00403040` -> `0045d3f0(0, 1, 0)` -> `00402c10`).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn stored_chain_is_own_group_at_time_zero() {
    let rest = |name: &str| osaka().transforms.iter().find(|t| t.name == name).unwrap().scalars;
    for (group, expected) in [
        (
            "osakaStand01",
            [
                0x418547ae, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0x00000000,
                0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0xbf9fe911, 0x4291aed9, 0x3e394515, 0x3f800000,
            ],
        ),
        (
            "osakaHechyo01",
            [
                0x418547ae, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0x00000000,
                0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0x00000000, 0x4291aed9, 0x3e394515, 0x3f800000,
            ],
        ),
        (
            "osakaWalk04",
            [
                0x418547ae, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0x00000000,
                0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0x3f6c04c5, 0x428ff196, 0x407a8e45, 0x3f800000,
            ],
        ),
        (
            "osakaSenti01",
            [
                0x418547ae, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0x00000000,
                0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0x00000000, 0x4291aed9, 0x3e39f3c7, 0x3f800000,
            ],
        ),
    ] {
        let clip = store().load_anim(group).unwrap();
        let chain = sample_chain(&clip, rest("osakaRoot"), rest("koshi"), 0.0).unwrap();
        assert_eq!(chain_matrix(chain.iter()).map(f32::to_bits), expected, "{group}");
    }
}

/// The first setter `stand(1t)` from a cold start with every input derived: instance `(200, 0, 200)` from actor
/// construction `00444a8e`, current pose = last constructed object `iceCreamRelease00` (`004448dd`) applying
/// `osakaIceCreamRelease00` at time 0, and stored chain = `osakaStand01` at time 0.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn cold_start_first_setter_from_derived_inputs() {
    let rest = |name: &str| osaka().transforms.iter().find(|t| t.name == name).unwrap().scalars;
    let chain_at_zero = |group: &str| {
        let clip = store().load_anim(group).unwrap();
        sample_chain(&clip, rest("osakaRoot"), rest("koshi"), 0.0).unwrap()
    };
    let initial_pose = chain_at_zero("osakaIceCreamRelease00");
    let stored = chain_matrix(chain_at_zero("osakaStand01").iter());
    let instance = [200.0, 0.0, 200.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let (position, yaw) = capture_root(&instance, initial_pose.iter(), &stored).unwrap();
    openosaka_testkit::assert_words_close_to_original(
        &[position[0].to_bits(), position[1].to_bits(), position[2].to_bits(), yaw.to_bits()],
        &[0x4301a1b0, 0x00000000, 0x4346ff3f, 0x3fc90fd8],
        "first setter",
    );
}
