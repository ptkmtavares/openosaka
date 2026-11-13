use crate::common::{osaka, store};
use openosaka_sim::walk::{sample_chain, wrap_query};

/// Four live prepare sequences: the prepare chain equals the
/// original osakaWalk04 group sampled at trunc(previous cursor) = 0..3 on HGM rest scalars.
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
        assert_eq!(chain[0][6].to_bits(), 0x418547ae);
        assert_eq!(chain[1][..6].iter().map(|v| v.to_bits()).collect::<Vec<_>>(), koshi, "query {query}");
    }
}
