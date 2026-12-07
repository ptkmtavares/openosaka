use openosaka_import::original::tga::TexturePixels;
use openosaka_import::{encode_lossless_r8, encode_lossless_rgba, encode_texture};

#[test]
fn lossless_mip_chain_uses_box_filter_with_edge_clamp() {
    // 3x1 R8: level 1 is the rounded mean of the first two texels, 0 and 10.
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

fn level0(ktx: &[u8]) -> Vec<u8> {
    let reader = ktx2::Reader::new(ktx).expect("ktx2 opens");
    let level = reader.levels().next().expect("level 0");
    zstd::bulk::decompress(level.data, level.uncompressed_byte_length as usize).expect("zstd")
}

/// Smooth RGBA pixels with alpha 255 unless `alpha` asks for a ramp.
fn pixels(width: u32, height: u32, alpha: bool) -> TexturePixels {
    let mut rgba = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let a = if alpha { (x * 255 / width.max(1)) as u8 } else { 255 };
            rgba.extend_from_slice(&[(x * 7 % 256) as u8, (y * 11 % 256) as u8, ((x + y) * 3 % 256) as u8, a]);
        }
    }
    TexturePixels { width, height, rgba }
}

fn check_container(width: u32, height: u32, alpha: bool) {
    let case = format!("{width}x{height} alpha {alpha}");
    let source = pixels(width, height, alpha);
    let ktx = encode_texture(&source, alpha).unwrap_or_else(|e| panic!("{case}: {e}"));
    assert_eq!(ktx, encode_texture(&source, alpha).expect("again"), "{case}: deterministic");
    let reader = ktx2::Reader::new(ktx.as_slice()).expect("ktx2");
    let header = reader.header();
    let levels = width.max(height).ilog2() + 1;
    assert_eq!(
        (header.pixel_width, header.pixel_height, header.face_count, header.layer_count),
        (width, height, 1, 0),
        "{case}"
    );
    assert_eq!((header.level_count, reader.levels().count() as u32), (levels, levels), "{case}: full mip chain");
    assert_eq!(header.supercompression_scheme, Some(ktx2::SupercompressionScheme::Zstandard), "{case}");
    assert_eq!(reader.transfer_function(), Some(ktx2::TransferFunction::Linear), "{case}");
    assert_eq!(reader.color_primaries(), Some(ktx2::ColorPrimaries::BT709), "{case}");
    if alpha || header.format.is_some() {
        assert_eq!(header.format, Some(ktx2::Format::R8G8B8A8_UNORM), "{case}");
        assert_eq!(level0(&ktx), source.rgba, "{case}: lossless level 0");
    }
}

#[test]
fn texture_containers_have_the_same_contract_for_every_size_and_alpha() {
    for (width, height) in [(1, 1), (3, 1), (1, 5), (37, 21), (64, 48)] {
        for alpha in [false, true] {
            check_container(width, height, alpha);
        }
    }
}
