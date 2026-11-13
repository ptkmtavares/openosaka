use openosaka_sim::controller::Clip;
use openosaka_sim::walk::Walk;

/// Live capture of updates 0-2 and 185-195 (natural arrival at 193, then two stopped
/// calls): captured walk words before `00403d30` (position, yaw, stopped, direction, projection,
/// rate) and the dt argument regenerate position, yaw and stopped byte after the motion step.
#[test]
fn walk_motion_step_and_arrival_match_original() {
    let cases: [(u32, [u32; 11], [u32; 5]); 14] = [
        (
            0x3f7fe5c9,
            [
                0x42fbcb8e, 0x00000000, 0x4349283b, 0x3fc90fd8, 0x08559db0, 0xbaadf000, 0x3f60b731, 0x00000000,
                0xbef54436, 0x4338f504, 0x3f6fb0d5,
            ],
            [0x42fd702f, 0x00000000, 0x4348b575, 0x400480a8, 0x00000000],
        ),
        (
            0x3f7fe5c9,
            [
                0x42fd702f, 0x00000000, 0x4348b575, 0x400480a8, 0x08559db0, 0xbaadf000, 0x3f60b730, 0x00000000,
                0xbef54436, 0x4337fc02, 0x3f6fb0d5,
            ],
            [0x42ff14d0, 0x00000000, 0x434842af, 0x400480a8, 0x00000000],
        ),
        (
            0x3f7fe5c9,
            [
                0x42ff14d0, 0x00000000, 0x434842af, 0x400480a8, 0x08559db0, 0xbaadf000, 0x3f60b731, 0x00000000,
                0xbef54437, 0x4337435e, 0x3f6fb0d5,
            ],
            [0x43005cb9, 0x00000000, 0x4347cfe9, 0x400480a8, 0x00000000],
        ),
        (
            0x3f7fffff,
            [
                0x438af860, 0x00000000, 0x42ec5dd3, 0x40048090, 0x08559db0, 0xbaadf000, 0x3f60b75c, 0x00000000,
                0xbef5438f, 0x413bad99, 0x3f6fb0d5,
            ],
            [0x438b6193, 0x00000000, 0x42eb7830, 0x40048090, 0x00000000],
        ),
        (
            0x3f7fffff,
            [
                0x438b6193, 0x00000000, 0x42eb7830, 0x40048090, 0x08559db0, 0xbaadf000, 0x3f60b75e, 0x00000000,
                0xbef54392, 0x412ba837, 0x3f6fb0d5,
            ],
            [0x438bcac6, 0x00000000, 0x42ea928d, 0x40048090, 0x00000000],
        ),
        (
            0x3f7fffff,
            [
                0x438bcac6, 0x00000000, 0x42ea928d, 0x40048090, 0x08559db0, 0xbaadf000, 0x3f60b75d, 0x00000000,
                0xbef54392, 0x41153c0d, 0x3f6fb0d5,
            ],
            [0x438c33f9, 0x00000000, 0x42e9acea, 0x40048091, 0x00000000],
        ),
        (
            0x3f7fffff,
            [
                0x438c33f9, 0x00000000, 0x42e9acea, 0x40048091, 0x08559db0, 0xbaadf000, 0x3f60b75d, 0x00000000,
                0xbef54393, 0x40fd9fc4, 0x3f6fb0d5,
            ],
            [0x438c9d2c, 0x00000000, 0x42e8c746, 0x40048091, 0x00000000],
        ),
        (
            0x3f7fffff,
            [
                0x438c9d2c, 0x00000000, 0x42e8c746, 0x40048091, 0x08559db0, 0xbaadf000, 0x3f60b761, 0x00000000,
                0xbef54383, 0x40d0c76a, 0x3f6fb0d5,
            ],
            [0x438d065f, 0x00000000, 0x42e7e1a3, 0x4004808e, 0x00000000],
        ),
        (
            0x3f7fffff,
            [
                0x438d065f, 0x00000000, 0x42e7e1a3, 0x4004808e, 0x08559db0, 0xbaadf000, 0x3f60b760, 0x00000000,
                0xbef54382, 0x40a7cf36, 0x3f6fb0d5,
            ],
            [0x438d6f92, 0x00000000, 0x42e6fc00, 0x4004808e, 0x00000000],
        ),
        (
            0x3f7fffff,
            [
                0x438d6f92, 0x00000000, 0x42e6fc00, 0x4004808e, 0x08559db0, 0xbaadf000, 0x3f60b761, 0x00000000,
                0xbef54382, 0x407dadfa, 0x3f6fb0d5,
            ],
            [0x438dd8c5, 0x00000000, 0x42e6165d, 0x4004808e, 0x00000000],
        ),
        (
            0x3f7fffff,
            [
                0x438dd8c5, 0x00000000, 0x42e6165d, 0x4004808e, 0x08559db0, 0xbaadf000, 0x3f60b761, 0x00000000,
                0xbef54382, 0x402bbd8e, 0x3f6fb0d5,
            ],
            [0x438e41f8, 0x00000000, 0x42e530ba, 0x4004808e, 0x00000000],
        ),
        (
            0x3f7fffff,
            [
                0x438e41f8, 0x00000000, 0x42e530ba, 0x4004808e, 0x08559db0, 0xbaadf000, 0x3f60b762, 0x00000000,
                0xbef54382, 0x3fc3d5e6, 0x3f6fb0d5,
            ],
            [0x438eab2b, 0x00000000, 0x42e44b17, 0x4004808e, 0x00000001],
        ),
        (
            0x00000000,
            [
                0x438eab2b, 0x00000000, 0x42e44b17, 0x4004808e, 0x08559db0, 0xbaadf001, 0x3f60b762, 0x00000000,
                0xbef54382, 0x3fc3d5e6, 0x3f6fb0d5,
            ],
            [0x438eab2b, 0x00000000, 0x42e44b17, 0x4004808e, 0x00000001],
        ),
        (
            0x00000000,
            [
                0x438eab2b, 0x00000000, 0x42e44b17, 0x4004808e, 0x08559db0, 0xbaadf001, 0x3f60b762, 0x00000000,
                0xbef54382, 0x3fc3d5e6, 0x3f6fb0d5,
            ],
            [0x438eab2b, 0x00000000, 0x42e44b17, 0x4004808e, 0x00000001],
        ),
    ];
    for (index, (dt, before, expected)) in cases.into_iter().enumerate() {
        let w = |i: usize| f32::from_bits(before[i]);
        let mut walk = Walk {
            clip: Clip::with_state(60, 0.0, 1000.0),
            position: [w(0), w(1), w(2)],
            yaw: w(3),
            stopped: before[5] & 0xff != 0,
            direction: [w(6), w(7), w(8)],
            remaining: w(9),
            rate: w(10),
            target: [0.0; 3],
        };
        let running = walk.update(f32::from_bits(dt));
        let words = [
            walk.position[0].to_bits(),
            walk.position[1].to_bits(),
            walk.position[2].to_bits(),
            walk.yaw.to_bits(),
            u32::from(walk.stopped),
        ];
        assert_eq!(words, expected, "case {index}");
        assert_eq!(running, !walk.stopped);
    }
}
