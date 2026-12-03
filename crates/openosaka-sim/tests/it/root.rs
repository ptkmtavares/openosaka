//! The root motion of the actor on the arithmetic of the original: the additive contribution of a blend step and the
//! accumulator that commits it, against captured calls. The contribution is compared to within the last bits that the
//! original's reciprocal estimate leaves (`openosaka_testkit::ORIGINAL_ULPS`).
use openosaka_sim::root::{RootAccumulator, contribution};
use openosaka_testkit::assert_words_close_to_original;

/// Live capture of 13 natural blend steps walk -> chairDown00.
/// (object +64..+6c, +70, root track t, root track ry) -> 00402e10 position/yaw arguments.
#[test]
#[expect(clippy::type_complexity, reason = "one-off tuple shape; an alias would only hide it")]
fn additive_contribution_matches_captured_arguments() {
    let cases: [([u32; 3], u32, [u32; 3], u32, [u32; 3], u32); 26] = [
        (
            [0xc38d0a65, 0x00000000, 0x3fe14788],
            0xc0019fff,
            [0x00000000, 0x00000000, 0xc06fc84d],
            0x00000000,
            [0xc38b5b88, 0x00000000, 0x4059ed76],
            0xc0019fff,
        ),
        (
            [0x00000000, 0x00000000, 0x00000000],
            0x00000000,
            [0xc38ec09e, 0x00000000, 0x00000000],
            0xbfb03fcd,
            [0xc38ec09d, 0x00000000, 0x00000000],
            0xbfb03fcd,
        ),
        (
            [0xc38d0a65, 0x00000000, 0x3fe14788],
            0xc0019fff,
            [0x00000000, 0x00000000, 0xc06fc84d],
            0x00000000,
            [0xc38b5b88, 0x00000000, 0x4059ed76],
            0xc0019fff,
        ),
        (
            [0x00000000, 0x00000000, 0x00000000],
            0x00000000,
            [0xc38ec09e, 0x00000000, 0x00000000],
            0xbfb03fcd,
            [0xc38ec09d, 0x00000000, 0x00000000],
            0xbfb03fcd,
        ),
        (
            [0xc38d0a65, 0x00000000, 0x3fe14788],
            0xc0019fff,
            [0x00000000, 0x00000000, 0xc06fc84d],
            0x00000000,
            [0xc38b5b88, 0x00000000, 0x4059ed76],
            0xc0019fff,
        ),
        (
            [0x00000000, 0x00000000, 0x00000000],
            0x00000000,
            [0xc38ec09e, 0x00000000, 0x00000000],
            0xbfb03fcd,
            [0xc38ec09d, 0x00000000, 0x00000000],
            0xbfb03fcd,
        ),
        (
            [0xc38d0a65, 0x00000000, 0x3fe14788],
            0xc0019fff,
            [0x00000000, 0x00000000, 0xc06fc84d],
            0x00000000,
            [0xc38b5b88, 0x00000000, 0x4059ed76],
            0xc0019fff,
        ),
        (
            [0x00000000, 0x00000000, 0x00000000],
            0x00000000,
            [0xc38ec09e, 0x00000000, 0x00000000],
            0xbfb03fcd,
            [0xc38ec09d, 0x00000000, 0x00000000],
            0xbfb03fcd,
        ),
        (
            [0xc38d0a65, 0x00000000, 0x3fe14788],
            0xc0019fff,
            [0x00000000, 0x00000000, 0xc06fc84d],
            0x00000000,
            [0xc38b5b88, 0x00000000, 0x4059ed76],
            0xc0019fff,
        ),
        (
            [0x00000000, 0x00000000, 0x00000000],
            0x00000000,
            [0xc38ec09e, 0x00000000, 0x00000000],
            0xbfb03fcd,
            [0xc38ec09d, 0x00000000, 0x00000000],
            0xbfb03fcd,
        ),
        (
            [0xc38d0a65, 0x00000000, 0x3fe14788],
            0xc0019fff,
            [0x00000000, 0x00000000, 0xc06fc84d],
            0x00000000,
            [0xc38b5b88, 0x00000000, 0x4059ed76],
            0xc0019fff,
        ),
        (
            [0x00000000, 0x00000000, 0x00000000],
            0x00000000,
            [0xc38ec09e, 0x00000000, 0x00000000],
            0xbfb03fcd,
            [0xc38ec09d, 0x00000000, 0x00000000],
            0xbfb03fcd,
        ),
        (
            [0xc38d0a65, 0x00000000, 0x3fe14788],
            0xc0019fff,
            [0x00000000, 0x00000000, 0xc06fc84d],
            0x00000000,
            [0xc38b5b88, 0x00000000, 0x4059ed76],
            0xc0019fff,
        ),
        (
            [0x00000000, 0x00000000, 0x00000000],
            0x00000000,
            [0xc38ec09e, 0x00000000, 0x00000000],
            0xbfb03fcd,
            [0xc38ec09d, 0x00000000, 0x00000000],
            0xbfb03fcd,
        ),
        (
            [0xc38d0a65, 0x00000000, 0x3fe14788],
            0xc0019fff,
            [0x00000000, 0x00000000, 0xc06fc84d],
            0x00000000,
            [0xc38b5b88, 0x00000000, 0x4059ed76],
            0xc0019fff,
        ),
        (
            [0x00000000, 0x00000000, 0x00000000],
            0x00000000,
            [0xc38ec09e, 0x00000000, 0x00000000],
            0xbfb03fcd,
            [0xc38ec09d, 0x00000000, 0x00000000],
            0xbfb03fcd,
        ),
        (
            [0xc38d0a65, 0x00000000, 0x3fe14788],
            0xc0019fff,
            [0x00000000, 0x00000000, 0xc06fc84d],
            0x00000000,
            [0xc38b5b88, 0x00000000, 0x4059ed76],
            0xc0019fff,
        ),
        (
            [0x00000000, 0x00000000, 0x00000000],
            0x00000000,
            [0xc38ec09e, 0x00000000, 0x00000000],
            0xbfb03fcd,
            [0xc38ec09d, 0x00000000, 0x00000000],
            0xbfb03fcd,
        ),
        (
            [0xc38d0a65, 0x00000000, 0x3fe14788],
            0xc0019fff,
            [0x00000000, 0x00000000, 0xc06fc84d],
            0x00000000,
            [0xc38b5b88, 0x00000000, 0x4059ed76],
            0xc0019fff,
        ),
        (
            [0x00000000, 0x00000000, 0x00000000],
            0x00000000,
            [0xc38ec09e, 0x00000000, 0x00000000],
            0xbfb03fcd,
            [0xc38ec09d, 0x00000000, 0x00000000],
            0xbfb03fcd,
        ),
        (
            [0xc38d0a65, 0x00000000, 0x3fe14788],
            0xc0019fff,
            [0x00000000, 0x00000000, 0xc06fc84d],
            0x00000000,
            [0xc38b5b88, 0x00000000, 0x4059ed76],
            0xc0019fff,
        ),
        (
            [0x00000000, 0x00000000, 0x00000000],
            0x00000000,
            [0xc38ec09e, 0x00000000, 0x00000000],
            0xbfb03fcd,
            [0xc38ec09d, 0x00000000, 0x00000000],
            0xbfb03fcd,
        ),
        (
            [0xc38d0a65, 0x00000000, 0x3fe14788],
            0xc0019fff,
            [0x00000000, 0x00000000, 0xc06fc84d],
            0x00000000,
            [0xc38b5b88, 0x00000000, 0x4059ed76],
            0xc0019fff,
        ),
        (
            [0x00000000, 0x00000000, 0x00000000],
            0x00000000,
            [0xc38ec09e, 0x00000000, 0x00000000],
            0xbfb03fcd,
            [0xc38ec09d, 0x00000000, 0x00000000],
            0xbfb03fcd,
        ),
        (
            [0xc38d0a65, 0x00000000, 0x3fe14788],
            0xc0019fff,
            [0x00000000, 0x00000000, 0xc06fc84d],
            0x00000000,
            [0xc38b5b88, 0x00000000, 0x4059ed76],
            0xc0019fff,
        ),
        (
            [0x00000000, 0x00000000, 0x00000000],
            0x00000000,
            [0xc38ec09e, 0x00000000, 0x00000000],
            0xbfb03fcd,
            [0xc38ec09d, 0x00000000, 0x00000000],
            0xbfb03fcd,
        ),
    ];
    for (index, (position, yaw, root_t, root_ry, expected, expected_yaw)) in cases.into_iter().enumerate() {
        let (origin, result_yaw) = contribution(
            position.map(f32::from_bits),
            f32::from_bits(yaw),
            root_t.map(f32::from_bits),
            f32::from_bits(root_ry),
        );
        let [x, y, z] = origin.map(f32::to_bits);
        assert_words_close_to_original(
            &[x, y, z, result_yaw.to_bits()],
            &[expected[0], expected[1], expected[2], expected_yaw],
            format!("case {index}"),
        );
    }
}

enum Op {
    Begin,
    Add(u32, [u32; 3], u32),
    Commit(Option<[u32; 3]>),
}

/// Same capture: 26 begin/add/commit calls regenerate every committed instance X/Z/yaw.
#[test]
fn accumulator_replays_captured_commits() {
    let ops = [
        Op::Begin,
        Op::Begin,
        Op::Add(0x3f6eeeef, [0xc38b5b88, 0x00000000, 0x4059ed76], 0xc0019fff),
        Op::Add(0x3d888889, [0xc38ec09d, 0x00000000, 0x00000000], 0xbfb03fcd),
        Op::Commit(None),
        Op::Commit(Some([0xc38b9579, 0x404b662a, 0xbffdb773])),
        Op::Begin,
        Op::Begin,
        Op::Add(0x3f5dddde, [0xc38b5b88, 0x00000000, 0x4059ed76], 0xc0019fff),
        Op::Add(0x3e088889, [0xc38ec09d, 0x00000000, 0x00000000], 0xbfb03fcd),
        Op::Commit(None),
        Op::Commit(Some([0xc38bcf69, 0x403cdede, 0xbff82ee6])),
        Op::Begin,
        Op::Begin,
        Op::Add(0x3f4ccccd, [0xc38b5b88, 0x00000000, 0x4059ed76], 0xc0019fff),
        Op::Add(0x3e4ccccd, [0xc38ec09d, 0x00000000, 0x00000000], 0xbfb03fcd),
        Op::Commit(None),
        Op::Commit(Some([0xc38c0959, 0x402e5792, 0xbff2a65b])),
        Op::Begin,
        Op::Begin,
        Op::Add(0x3f3bbbbc, [0xc38b5b88, 0x00000000, 0x4059ed76], 0xc0019fff),
        Op::Add(0x3e888889, [0xc38ec09d, 0x00000000, 0x00000000], 0xbfb03fcd),
        Op::Commit(None),
        Op::Commit(Some([0xc38c434a, 0x401fd046, 0xbfed1dd0])),
        Op::Begin,
        Op::Begin,
        Op::Add(0x3f2aaaaa, [0xc38b5b88, 0x00000000, 0x4059ed76], 0xc0019fff),
        Op::Add(0x3eaaaaab, [0xc38ec09d, 0x00000000, 0x00000000], 0xbfb03fcd),
        Op::Commit(None),
        Op::Commit(Some([0xc38c7d39, 0x401148f9, 0xbfe79542])),
        Op::Begin,
        Op::Begin,
        Op::Add(0x3f19999a, [0xc38b5b88, 0x00000000, 0x4059ed76], 0xc0019fff),
        Op::Add(0x3ecccccd, [0xc38ec09d, 0x00000000, 0x00000000], 0xbfb03fcd),
        Op::Commit(None),
        Op::Commit(Some([0xc38cb72a, 0x4002c1ae, 0xbfe20cb8])),
        Op::Begin,
        Op::Begin,
        Op::Add(0x3f088888, [0xc38b5b88, 0x00000000, 0x4059ed76], 0xc0019fff),
        Op::Add(0x3eeeeeef, [0xc38ec09d, 0x00000000, 0x00000000], 0xbfb03fcd),
        Op::Commit(None),
        Op::Commit(Some([0xc38cf11a, 0x3fe874c1, 0xbfdc842b])),
        Op::Begin,
        Op::Begin,
        Op::Add(0x3eeeeeee, [0xc38b5b88, 0x00000000, 0x4059ed76], 0xc0019fff),
        Op::Add(0x3f088889, [0xc38ec09d, 0x00000000, 0x00000000], 0xbfb03fcd),
        Op::Commit(None),
        Op::Commit(Some([0xc38d2b0a, 0x3fcb6629, 0xbfd6fba0])),
        Op::Begin,
        Op::Begin,
        Op::Add(0x3ecccccc, [0xc38b5b88, 0x00000000, 0x4059ed76], 0xc0019fff),
        Op::Add(0x3f19999a, [0xc38ec09d, 0x00000000, 0x00000000], 0xbfb03fcd),
        Op::Commit(None),
        Op::Commit(Some([0xc38d64fb, 0x3fae5791, 0xbfd17314])),
        Op::Begin,
        Op::Begin,
        Op::Add(0x3eaaaaaa, [0xc38b5b88, 0x00000000, 0x4059ed76], 0xc0019fff),
        Op::Add(0x3f2aaaab, [0xc38ec09d, 0x00000000, 0x00000000], 0xbfb03fcd),
        Op::Commit(None),
        Op::Commit(Some([0xc38d9eeb, 0x3f9148f9, 0xbfcbea88])),
        Op::Begin,
        Op::Begin,
        Op::Add(0x3e888888, [0xc38b5b88, 0x00000000, 0x4059ed76], 0xc0019fff),
        Op::Add(0x3f3bbbbc, [0xc38ec09d, 0x00000000, 0x00000000], 0xbfb03fcd),
        Op::Commit(None),
        Op::Commit(Some([0xc38dd8dc, 0x3f6874c1, 0xbfc661fc])),
        Op::Begin,
        Op::Begin,
        Op::Add(0x3e4ccccc, [0xc38b5b88, 0x00000000, 0x4059ed76], 0xc0019fff),
        Op::Add(0x3f4ccccd, [0xc38ec09d, 0x00000000, 0x00000000], 0xbfb03fcd),
        Op::Commit(None),
        Op::Commit(Some([0xc38e12cc, 0x3f2e5791, 0xbfc0d970])),
        Op::Begin,
        Op::Begin,
        Op::Add(0x3e088888, [0xc38b5b88, 0x00000000, 0x4059ed76], 0xc0019fff),
        Op::Add(0x3f5dddde, [0xc38ec09d, 0x00000000, 0x00000000], 0xbfb03fcd),
        Op::Commit(None),
        Op::Commit(Some([0xc38e4cbc, 0x3ee874c1, 0xbfbb50e5])),
    ];
    let mut accumulator = RootAccumulator::default();
    for (index, op) in ops.into_iter().enumerate() {
        match op {
            Op::Begin => accumulator.begin(),
            Op::Add(weight, position, yaw) => {
                accumulator.add(f32::from_bits(weight), position.map(f32::from_bits), f32::from_bits(yaw)).unwrap()
            }
            Op::Commit(expected) => {
                let result = accumulator.commit().map(|(x, z, yaw)| [x.to_bits(), z.to_bits(), yaw.to_bits()]);
                assert_eq!(result, expected, "op {index}");
            }
        }
    }
}

#[test]
fn accumulator_rejects_invalid_or_unbounded_angles() {
    for yaw in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX] {
        let mut accumulator = RootAccumulator::default();
        accumulator.begin();
        accumulator.add(1.0, [0.0; 3], 0.0).unwrap();
        assert!(accumulator.add(1.0, [10.0, 0.0, 0.0], yaw).is_err(), "yaw: {yaw}");
        assert_eq!(accumulator.commit(), Some((0.0, 0.0, 0.0)), "failed contribution must not alter the sum");
    }
    let mut accumulator = RootAccumulator::default();
    accumulator.begin();
    accumulator.add(1.0, [0.0; 3], 0.0).unwrap();
    assert!(accumulator.add(f32::MAX, [2.0, 0.0, 0.0], 0.0).is_err());
    assert_eq!(accumulator.commit(), Some((0.0, 0.0, 0.0)));
}
