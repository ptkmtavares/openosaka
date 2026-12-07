//! The walk of the actor on the imported `osakaWalk04` clip, against words captured from the original: the sampled
//! chain of a preparation and a whole autonomous walk.
use openosaka_sim::controller::Clip;
use openosaka_sim::walk::{Walk, sample_chain, wrap_query};

use crate::support::imported::{osaka, store};

/// Walk words at 00403de6 of the first update; its clip advance uses DT0.
const DT0: u32 = 0x3f7fe5c9;
const START: [u32; 40] = [
    0x004e3674, 0x08ce5f80, 0x08ce5f84, 0x08ce5f85, 0xbaadf000, 0x05dc2da0, 0x418547ae, 0x00000000, 0x00000000,
    0x00000000, 0x00000000, 0x418547ae, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x418547ae, 0x00000000,
    0x3f6c04c5, 0x428ff196, 0x407a8e45, 0x3f800000, 0x00000000, 0x0000003c, 0x447a0000, 0x42fc95f3, 0x00000000,
    0x43484f0e, 0x402d2770, 0x08559e00, 0xbaadf000, 0x3ed8411f, 0x00000000, 0xbf680b4f, 0x420ba4ea, 0x3f6fb0d5,
    0x00000000, 0x430db1c4, 0x00000000, 0x432741b6,
];
const DT: [u32; 22] = [
    0x3f7fe5c9, 0x3f7fe5c9, 0x3f7fe5c9, 0x3f7fe5c9, 0x3f7fe5c9, 0x3f7fe5c9, 0x3f7fe5c9, 0x3f7fe5c9, 0x3f7fffff,
    0x3f7fffff, 0x3f7fffff, 0x3f7fffff, 0x3f7fffff, 0x3f7fffff, 0x3f7fffff, 0x3f7fffff, 0x3f7fffff, 0x3f7fffff,
    0x3f7fffff, 0x3f7fffff, 0x3f7fffff, 0x3f7fffff,
];
const PREPARED: [[u32; 5]; 22] = [
    [0x3f7fe5c9, 0x3ed84126, 0x00000000, 0xbf680b50, 0x4202329f],
    [0x3fffe5c9, 0x3ed8412b, 0x00000000, 0xbf680b4f, 0x41fea017],
    [0x403fec57, 0x3ed84130, 0x00000000, 0xbf680b4d, 0x41f69e22],
    [0x407fe5c9, 0x3ed8412e, 0x00000000, 0xbf680b4d, 0x41ee9c2b],
    [0x409fef9e, 0x3ed84135, 0x00000000, 0xbf680b4c, 0x41e69a38],
    [0x40bfec57, 0x3ed84133, 0x00000000, 0xbf680b4b, 0x41de9841],
    [0x40dfe910, 0x3ed84132, 0x00000000, 0xbf680b4b, 0x41d362e8],
    [0x40ffe5c9, 0x3ed84132, 0x00000000, 0xbf680b4c, 0x41c82d91],
    [0x410ff141, 0x3ed84131, 0x00000000, 0xbf680b4b, 0x41bcf838],
    [0x411ff141, 0x3ed84134, 0x00000000, 0xbf680b4b, 0x41b2ba27],
    [0x412ff141, 0x3ed84137, 0x00000000, 0xbf680b4b, 0x41a87c14],
    [0x413ff141, 0x3ed8413c, 0x00000000, 0xbf680b4b, 0x419e3e03],
    [0x414ff141, 0x3ed8413e, 0x00000000, 0xbf680b49, 0x419503aa],
    [0x415ff141, 0x3ed84142, 0x00000000, 0xbf680b48, 0x418bc953],
    [0x416ff141, 0x3ed84146, 0x00000000, 0xbf680b46, 0x41828efa],
    [0x417ff141, 0x3ed8414b, 0x00000000, 0xbf680b46, 0x4174c81e],
    [0x4187f8a0, 0x3ed84151, 0x00000000, 0xbf680b45, 0x4164724a],
    [0x418ff8a0, 0x3ed84156, 0x00000000, 0xbf680b44, 0x41541c70],
    [0x4197f8a0, 0x3ed8415c, 0x00000000, 0xbf680b43, 0x41459e07],
    [0x419ff8a0, 0x3ed84163, 0x00000000, 0xbf680b41, 0x41371f99],
    [0x41a7f8a0, 0x3ed8416a, 0x00000000, 0xbf680b40, 0x412a5788],
    [0x41aff8a0, 0x3ed84172, 0x00000000, 0xbf680b3d, 0x411d8f74],
];
/// x, y, z, yaw, stopped byte at 00403de6 (motion done, clip cursor not yet advanced).
const UPDATED: [[u32; 5]; 22] = [
    [0x42fd6058, 0x00000000, 0x434775e1, 0x402d2770, 0x00000000],
    [0x42fe2abd, 0x00000000, 0x43469cb4, 0x402d276f, 0x00000000],
    [0x42fef523, 0x00000000, 0x4345c387, 0x402d276e, 0x00000000],
    [0x42ffbf88, 0x00000000, 0x4344ea5a, 0x402d276f, 0x00000000],
    [0x430044f7, 0x00000000, 0x4344112d, 0x402d276e, 0x00000000],
    [0x4300aa2a, 0x00000000, 0x43433800, 0x402d276e, 0x00000000],
    [0x43010f5d, 0x00000000, 0x43425ed3, 0x402d276e, 0x00000000],
    [0x43017490, 0x00000000, 0x434185a6, 0x402d276e, 0x00000000],
    [0x4301d9cd, 0x00000000, 0x4340ac63, 0x402d276e, 0x00000000],
    [0x43023f0a, 0x00000000, 0x433fd320, 0x402d276e, 0x00000000],
    [0x4302a447, 0x00000000, 0x433ef9dd, 0x402d276d, 0x00000000],
    [0x43030984, 0x00000000, 0x433e209a, 0x402d276d, 0x00000000],
    [0x43036ec1, 0x00000000, 0x433d4757, 0x402d276c, 0x00000000],
    [0x4303d3fe, 0x00000000, 0x433c6e14, 0x402d276c, 0x00000000],
    [0x4304393b, 0x00000000, 0x433b94d1, 0x402d276b, 0x00000000],
    [0x43049e78, 0x00000000, 0x433abb8e, 0x402d276b, 0x00000000],
    [0x430503b5, 0x00000000, 0x4339e24b, 0x402d276a, 0x00000000],
    [0x430568f2, 0x00000000, 0x43390908, 0x402d2769, 0x00000000],
    [0x4305ce2f, 0x00000000, 0x43382fc5, 0x402d2768, 0x00000000],
    [0x4306336c, 0x00000000, 0x43375682, 0x402d2767, 0x00000000],
    [0x430698a9, 0x00000000, 0x43367d3f, 0x402d2766, 0x00000000],
    [0x4306fde6, 0x00000000, 0x4335a3fc, 0x402d2765, 0x00000000],
];

/// Live capture of the prepare sequence: from the walk state after its first update, 22 further
/// prepare+update pairs are generated natively (chain sampled from the original osakaWalk04,
/// instance from the walk's own output) and match every captured word.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn walk_runs_autonomously_against_captured_updates() {
    let rest = |name: &str| osaka().transforms.iter().find(|t| t.name == name).unwrap().scalars;
    let clip = store().load_anim("osakaWalk04").unwrap();
    let w = |index: usize| f32::from_bits(START[index]);
    let mut walk = Walk {
        clip: Clip::with_state(START[23] as i32, w(22), w(24)),
        position: [w(25), w(26), w(27)],
        yaw: w(28),
        stopped: START[30] & 0xff != 0,
        direction: [w(31), w(32), w(33)],
        remaining: w(34),
        rate: w(35),
        target: [w(37), w(38), w(39)],
    };
    walk.clip.advance(f32::from_bits(DT0));
    for (index, dt) in DT.iter().enumerate() {
        let query = wrap_query(walk.clip.query_time(), walk.clip.frames() as f32);
        let chain = sample_chain(&clip, rest("osakaRoot"), rest("koshi"), query).unwrap();
        let instance = walk.instance();
        walk.prepare(chain.iter(), &instance);
        let prepared = [
            walk.clip.cursor().to_bits(),
            walk.direction[0].to_bits(),
            walk.direction[1].to_bits(),
            walk.direction[2].to_bits(),
            walk.remaining.to_bits(),
        ];
        openosaka_testkit::assert_words_close_to_original(&prepared, &PREPARED[index], format!("prepare {index}"));
        walk.update(f32::from_bits(*dt));
        let updated = [
            walk.position[0].to_bits(),
            walk.position[1].to_bits(),
            walk.position[2].to_bits(),
            walk.yaw.to_bits(),
            u32::from(walk.stopped),
        ];
        openosaka_testkit::assert_words_close_to_original(
            &updated[..4],
            &UPDATED[index][..4],
            format!("update {index}"),
        );
        assert_eq!(updated[4], UPDATED[index][4], "update {index} stopped");
    }
}

/// Four live prepare sequences: the prepare chain equals the original osakaWalk04 group sampled at the truncated
/// previous cursor 0..3 on the HGM rest scalars.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn walk_chain_regenerates_captured_prepare_inputs_from_source_assets() {
    let rest = |name: &str| osaka().transforms.iter().find(|t| t.name == name).unwrap().scalars;
    let clip = store().load_anim("osakaWalk04").unwrap();
    let expected: [(u32, [u32; 6]); 4] = [
        (0x0, [0x3d62ab26, 0x408a3dc2, 0x3e70a138, 0x3a7d3b2a, 0x3a7d3b2a, 0x3a7d3b2a]),
        (0xbf6fc84d, [0x3d34a56f, 0x408a363f, 0x3e8e80e0, 0x3a5209fe, 0x3a5209fe, 0x3a5209fe]),
        (0xbfefc84d, [0x3d069fb8, 0x408a2ebc, 0x3ead4994, 0x3a26d8d2, 0x3a26d8d2, 0x3a26d8d2]),
        (0xc033d639, [0x3cb13404, 0x408a2739, 0x3ecc1249, 0x39f74f4a, 0x39f74f4a, 0x39f74f4a]),
    ];
    for (query, (root_z, koshi)) in expected.iter().enumerate() {
        let chain = sample_chain(&clip, rest("osakaRoot"), rest("koshi"), wrap_query(query as f32, 60.0)).unwrap();
        assert_eq!(chain[0][2].to_bits(), *root_z, "query {query}");
        assert_eq!(chain[0][6].to_bits(), 0x418547ae, "query {query}");
        assert_eq!(chain[1][..6].iter().map(|v| v.to_bits()).collect::<Vec<_>>(), koshi, "query {query}");
    }
}
