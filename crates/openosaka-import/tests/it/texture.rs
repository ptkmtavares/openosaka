use openosaka_import::{encode_lossless_r8, encode_lossless_rgba};

#[test]
fn lossless_mip_chain_uses_box_filter_with_edge_clamp() {
    // 3x1 R8: level 0 = [0, 10, 200]; level 1 = 1x1 average of (0,10,clamped 200... -> texels x0=0,x1=1) = 5.
    let ktx = encode_lossless_r8(3, 1, &[0, 10, 200]).expect("encode");
    let reader = ktx2::Reader::new(ktx.as_slice()).expect("ktx2");
    assert_eq!(reader.header().format, Some(ktx2::Format::R8_UNORM));
    assert_eq!(reader.header().level_count, 2);
    let l1 = reader.levels().nth(1).expect("level 1");
    assert_eq!(zstd::bulk::decompress(l1.data, l1.uncompressed_byte_length as usize).expect("zstd"), [5]);

    // 2x2 RGBA: per-channel rounded mean.
    let rgba = [0, 0, 0, 255, 4, 4, 4, 255, 0, 0, 0, 255, 1, 1, 1, 255];
    let ktx = encode_lossless_rgba(2, 2, &rgba).expect("encode");
    let reader = ktx2::Reader::new(ktx.as_slice()).expect("ktx2");
    let l1 = reader.levels().nth(1).expect("level 1");
    assert_eq!(zstd::bulk::decompress(l1.data, l1.uncompressed_byte_length as usize).expect("zstd"), [1, 1, 1, 255]);
}

#[test]
fn rejects_mismatched_buffer() {
    assert!(matches!(encode_lossless_rgba(2, 2, &[0; 15]), Err(openosaka_import::ImportError::Contract(_))));
    assert!(matches!(encode_lossless_r8(0, 2, &[]), Err(openosaka_import::ImportError::Contract(_))));
}
