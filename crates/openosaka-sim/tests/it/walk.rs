use openosaka_sim::walk::prepare;

fn f(words: [u32; 9]) -> [f32; 9] {
    words.map(f32::from_bits)
}
fn v(words: [u32; 3]) -> [f32; 3] {
    words.map(f32::from_bits)
}

/// Captured natural preparations (three live sequences):
/// chain/instance/current/target inputs regenerate the stored direction and projection words.
#[test]
#[expect(clippy::type_complexity, reason = "one-off tuple shape; an alias would only hide it")]
fn prepare_regenerates_captured_direction_and_projection() {
    let cases: [(&[[u32; 9]], [u32; 9], [u32; 3], [u32; 3], [u32; 4]); 3] = [
        (
            &[
                [0, 0, 0, 0, 0, 0, 0x418547ae, 0x418547ae, 0x418547ae],
                [0xbd983484, 0x408be962, 0x3c31ee24, 0, 0, 0, 0x3f800000, 0x3f800000, 0x3f800000],
            ],
            [0x4301a1b0, 0, 0x4346ff3f, 0, 0x3fc90fd8, 0, 0x3f800000, 0x3f800000, 0x3f800000],
            [0x42fbcb8e, 0, 0x4349283b],
            [0x430db1c4, 0, 0x432741b6],
            [0x3ed8411f, 0, 0xbf680b4f, 0x420ba4ea],
        ),
        (
            &[
                [0, 0, 0xc115dd30, 0, 0, 0, 0x418547ae, 0x418547ae, 0x418547ae],
                [
                    0xbd698dfc, 0x4089f2a3, 0x3f6ccc09, 0xba32b092, 0xba32b092, 0xba32b092, 0x3f800000, 0x3f800000,
                    0x3f800000,
                ],
            ],
            [0x43023f0a, 0, 0x433fd320, 0, 0x402d276e, 0, 0x3f800000, 0x3f800000, 0x3f800000],
            [0x43023f0a, 0, 0x433fd320],
            [0x430db1c4, 0, 0x432741b6],
            [0x3ed84137, 0, 0xbf680b4b, 0x41a87c14],
        ),
        (
            &[
                [0, 0, 0xc19d5b72, 0, 0, 0, 0x418547ae, 0x418547ae, 0x418547ae],
                [
                    0xbdbd477c, 0x408af238, 0x3fcc9454, 0xbaa50508, 0xbaa50508, 0xbaa50508, 0x3f800000, 0x3f800000,
                    0x3f800000,
                ],
            ],
            [0x430698a9, 0, 0x43367d3f, 0, 0x402d2766, 0, 0x3f800000, 0x3f800000, 0x3f800000],
            [0x430698a9, 0, 0x43367d3f],
            [0x430db1c4, 0, 0x432741b6],
            [0x3ed84172, 0, 0xbf680b3d, 0x411d8f74],
        ),
    ];
    for (chain, instance, current, target, expected) in cases {
        let chain: Vec<[f32; 9]> = chain.iter().map(|node| f(*node)).collect();
        let result = prepare(chain.iter(), &f(instance), v(current), v(target));
        let words = [
            result.direction[0].to_bits(),
            result.direction[1].to_bits(),
            result.direction[2].to_bits(),
            result.projection.to_bits(),
        ];
        assert_eq!(words, expected);
    }
}
