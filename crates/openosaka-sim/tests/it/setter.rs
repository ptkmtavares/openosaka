//! The setter of the actor's objects on captured inputs: the root it writes is the root the original wrote, to within
//! the last bits that the original's reciprocal estimate leaves (`openosaka_testkit::ORIGINAL_ULPS`).
use openosaka_sim::walk::capture_root;
use openosaka_testkit::assert_words_close_to_original;

struct Case {
    instance: [u32; 9],
    chain: [[u32; 9]; 2],
    stored: [u32; 16],
    out: [u32; 4],
    t2: [u32; 16],
}

/// Live capture of six natural non-`continue` setter calls (stand, hechyo01, walk,
/// hechyo01, senti01, walk). Inputs are the captured instance/chain/stored matrix; outputs are
/// the object's `+64..+70` after `004031f0` returns.
const CASES: [Case; 6] = [
    // seq 0 stand
    Case {
        instance: [
            0x43480000, 0x00000000, 0x43480000, 0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x3f800000, 0x3f800000,
        ],
        chain: [
            [
                0xc296e613, 0x00000000, 0x00000000, 0x00000000, 0x3fc90fd8, 0x00000000, 0x418547ae, 0x418547ae,
                0x418547ae,
            ],
            [
                0xbc72495e, 0x3f8f923a, 0x3ea1b5c8, 0xbe16e158, 0x00000000, 0x00000000, 0x3f800000, 0x3f800000,
                0x3f800000,
            ],
        ],
        stored: [
            0x418547ae, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0x00000000, 0x00000000,
            0x00000000, 0x418547ae, 0x00000000, 0xbf9fe911, 0x4291aed9, 0x3e394515, 0x3f800000,
        ],
        out: [0x4301a1b0, 0x00000000, 0x4346ff3f, 0x3fc90fd8],
        t2: [
            0x34a88859, 0x00000000, 0xbf7fffff, 0x00000000, 0x00000000, 0x3f7fffff, 0x00000000, 0x00000000, 0x3f7fffff,
            0x00000000, 0x34a88859, 0x00000000, 0x4301a1b0, 0xc2589e85, 0x4346ff3f, 0x3f7fffff,
        ],
    },
    // seq 7 hechyo01
    Case {
        instance: [
            0x4301a1b0, 0x00000000, 0x4346ff3f, 0x00000000, 0x3fc90fd8, 0x00000000, 0x3f800000, 0x3f800000, 0x3f800000,
        ],
        chain: [
            [
                0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x418547ae,
                0x418547ae,
            ],
            [
                0xbd983484, 0x408be962, 0x3c31ee24, 0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x3f800000,
                0x3f800000,
            ],
        ],
        stored: [
            0x418547ae, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0x00000000, 0x00000000,
            0x00000000, 0x418547ae, 0x00000000, 0x00000000, 0x4291aed9, 0x3e394515, 0x3f800000,
        ],
        out: [0x4301a1af, 0x00000000, 0x43483c36, 0x3fc90fd8],
        t2: [
            0x34a88859, 0x00000000, 0xbf7fffff, 0x00000000, 0x00000000, 0x3f7fffff, 0x00000000, 0x00000000, 0x3f7fffff,
            0x00000000, 0x34a88859, 0x00000000, 0x4301a1af, 0x00000000, 0x43483c36, 0x3f7fffff,
        ],
    },
    // seq 14 walk
    Case {
        instance: [
            0x4301a1af, 0x00000000, 0x43483c36, 0x00000000, 0x3fc90fd8, 0x00000000, 0x3f800000, 0x3f800000, 0x3f800000,
        ],
        chain: [
            [
                0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x418547ae,
                0x418547ae,
            ],
            [
                0x358ae080, 0x408be962, 0x3c31e2c3, 0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x3f800000,
                0x3f800000,
            ],
        ],
        stored: [
            0x418547ae, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0x00000000, 0x00000000,
            0x00000000, 0x418547ae, 0x00000000, 0x3f6c04c5, 0x428ff196, 0x407a8e45, 0x3f800000,
        ],
        out: [0x42fbcb86, 0x00000000, 0x43492839, 0x3fc90fd8],
        t2: [
            0x34a88859, 0x00000000, 0xbf7fffff, 0x00000000, 0x00000000, 0x3f7fffff, 0x00000000, 0x00000000, 0x3f7fffff,
            0x00000000, 0x34a88859, 0x00000000, 0x42fbcb86, 0x3f5ea100, 0x43492839, 0x3f7fffff,
        ],
    },
    // seq 33 hechyo01
    Case {
        instance: [
            0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x3f800000, 0x3f800000,
        ],
        chain: [
            [
                0x438f94cd, 0x00000000, 0xc31b68d5, 0x00000000, 0x402784a5, 0x00000000, 0x418547ae, 0x418547ae,
                0x418547ae,
            ],
            [
                0x00000000, 0x408be962, 0x3c31dee0, 0x36cec480, 0x00000000, 0x00000000, 0x3f800000, 0x3f800000,
                0x3f800000,
            ],
        ],
        stored: [
            0x418547ae, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0x00000000, 0x00000000,
            0x00000000, 0x418547ae, 0x00000000, 0x00000000, 0x4291aed9, 0x3e394515, 0x3f800000,
        ],
        out: [0x438f94cb, 0x00000000, 0xc31b68d0, 0x402784a5],
        t2: [
            0xbf5da2b2, 0x00000000, 0xbf001dab, 0x00000000, 0x00000000, 0x3f7fffff, 0x00000000, 0x00000000, 0x3f001dab,
            0x00000000, 0xbf5da2b3, 0x00000000, 0x438f94cb, 0x00000000, 0xc31b68d0, 0x3f7fffff,
        ],
    },
    // seq 40 senti01
    Case {
        instance: [
            0x438f94cb, 0x00000000, 0xc31b68d0, 0x00000000, 0x402784a5, 0x00000000, 0x3f800000, 0x3f800000, 0x3f800000,
        ],
        chain: [
            [
                0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x418547ae,
                0x418547ae,
            ],
            [
                0x358ae080, 0x408be962, 0x3c31e2c3, 0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x3f800000,
                0x3f800000,
            ],
        ],
        stored: [
            0x418547ae, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0x00000000, 0x00000000,
            0x00000000, 0x418547ae, 0x00000000, 0x00000000, 0x4291aed9, 0x3e39f3c7, 0x3f800000,
        ],
        out: [0x438f94be, 0x00000000, 0xc31b68a8, 0x402784a5],
        t2: [
            0xbf5da2b3, 0x00000000, 0xbf001dab, 0x00000000, 0x00000000, 0x3f7fffff, 0x80000000, 0x00000000, 0x3f001dab,
            0x00000000, 0xbf5da2b3, 0x00000000, 0x438f94be, 0x00000000, 0xc31b68a8, 0x3f7fffff,
        ],
    },
    // seq 47 walk
    Case {
        instance: [
            0x438f94be, 0x00000000, 0xc31b68a8, 0x00000000, 0x402784a5, 0x00000000, 0x3f800000, 0x3f800000, 0x3f800000,
        ],
        chain: [
            [
                0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x418547ae,
                0x418547ae,
            ],
            [
                0x00000000, 0x408be962, 0x3c329a15, 0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x3f800000,
                0x3f800000,
            ],
        ],
        stored: [
            0x418547ae, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0x00000000, 0x00000000,
            0x00000000, 0x418547ae, 0x00000000, 0x3f6c04c5, 0x428ff196, 0x407a8e45, 0x3f800000,
        ],
        out: [0x438f0bc2, 0x00000000, 0xc317b719, 0x402784a5],
        t2: [
            0xbf5da2b3, 0x00000000, 0xbf001dab, 0x00000000, 0x00000000, 0x3f7fffff, 0x80000000, 0x00000000, 0x3f001dab,
            0x00000000, 0xbf5da2b3, 0x00000000, 0x438f0bc2, 0x3f5ea100, 0xc317b719, 0x3f7fffff,
        ],
    },
];

#[test]
fn setter_root_capture_matches_original() {
    for (index, case) in CASES.iter().enumerate() {
        let chain = case.chain.map(|node| node.map(f32::from_bits));
        let stored = case.stored.map(f32::from_bits);
        let (position, yaw) = capture_root(&case.instance.map(f32::from_bits), chain.iter(), &stored).unwrap();
        let words = [position[0].to_bits(), position[1].to_bits(), position[2].to_bits(), yaw.to_bits()];
        assert_words_close_to_original(&words, &case.out, format!("case {index} (t2 {:08x?})", case.t2));
    }
}
