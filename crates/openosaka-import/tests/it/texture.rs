use openosaka_import::original::tga::{TexturePixels, decode_tga};
use openosaka_import::source::SourcePacks;
use openosaka_import::source::catalog::PACKS;
use openosaka_import::{encode_lossless_r8, encode_lossless_rgba, encode_texture};
use openosaka_testkit::original;

struct Tex {
    name: String,
    alpha: bool,
    pixels: TexturePixels,
}

/// All corpus textures in catalog order; `alpha` = TGA pixel depth 32 (rule of `SceneAssets::material_texture_has_alpha`).
fn corpus() -> Vec<Tex> {
    let mut out = Vec::new();
    for pack in PACKS.iter().filter(|p| p.file.starts_with("model/texture")) {
        let sources = SourcePacks::load(&original(), &[pack.file]).expect("load texture pack");
        for entry in pack.entries {
            let tga = sources.member(pack.file, entry.name).expect("member");
            out.push(Tex {
                name: format!("{}:{}", pack.file, entry.name),
                alpha: tga[16] == 32,
                pixels: decode_tga(tga).expect("decode tga"),
            });
        }
    }
    out
}

/// Runs `f` over the corpus on 6 threads; results come back in corpus order, so output is deterministic.
fn par_map<T: Send>(texs: &[Tex], f: impl Fn(&Tex) -> T + Sync) -> Vec<T> {
    let chunk = texs.len().div_ceil(6).max(1);
    std::thread::scope(|s| {
        let f = &f;
        let handles: Vec<_> =
            texs.chunks(chunk).map(|c| s.spawn(move || c.iter().map(f).collect::<Vec<_>>())).collect();
        handles.into_iter().flat_map(|h| h.join().expect("worker")).collect()
    })
}

fn level0(ktx: &[u8]) -> Vec<u8> {
    let reader = ktx2::Reader::new(ktx).expect("ktx2 opens");
    let level = reader.levels().next().expect("level 0");
    zstd::bulk::decompress(level.data, level.uncompressed_byte_length as usize).expect("zstd")
}

fn psnr_rgb(a: &[u8], b: &[u8]) -> f64 {
    let mut sq = 0f64;
    for (p, q) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        for c in 0..3 {
            let d = f64::from(p[c]) - f64::from(q[c]);
            sq += d * d;
        }
    }
    let mse = sq / (a.len() / 4 * 3) as f64;
    if mse == 0.0 { f64::INFINITY } else { 10.0 * (255.0f64 * 255.0 / mse).log10() }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn corpus_has_252_textures() {
    assert_eq!(corpus().len(), 252);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn every_alpha_texture_is_lossless() {
    let texs: Vec<Tex> = corpus().into_iter().filter(|t| t.alpha).collect();
    assert!(!texs.is_empty());
    let bad: Vec<_> = par_map(&texs, |t| {
        let ktx = encode_texture(&t.pixels, true).expect("encode");
        let reader = ktx2::Reader::new(ktx.as_slice()).expect("ktx2");
        (reader.header().format == Some(ktx2::Format::R8G8B8A8_UNORM) && level0(&ktx) == t.pixels.rgba)
            .then_some(())
            .is_none()
            .then(|| t.name.clone())
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(bad.is_empty(), "not lossless: {bad:?}");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn every_opaque_texture_is_close() {
    let texs: Vec<Tex> = corpus().into_iter().filter(|t| !t.alpha).collect();
    assert!(!texs.is_empty());
    // (name, is_uastc, psnr for UASTC / lossless-equal for fallback)
    let results = par_map(&texs, |t| {
        let ktx = encode_texture(&t.pixels, false).expect("encode");
        let reader = ktx2::Reader::new(ktx.as_slice()).expect("ktx2");
        if reader.header().format.is_some() {
            assert_eq!(reader.header().format, Some(ktx2::Format::R8G8B8A8_UNORM), "{}", t.name);
            return (t.name.clone(), false, level0(&ktx) == t.pixels.rgba, f64::INFINITY);
        }
        let transcoder = basisu::Transcoder::new(&ktx).expect("basisu opens the KTX2");
        assert_eq!(transcoder.source_format(), basisu::SourceFormat::UastcLdr);
        let rgba = transcoder.transcode(0, basisu::TargetFormat::Rgba32, basisu::DecodeFlags::NONE).expect("transcode");
        assert_eq!(rgba.len(), t.pixels.rgba.len(), "{}", t.name);
        let opaque = rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
        (t.name.clone(), true, opaque, psnr_rgb(&t.pixels.rgba, &rgba))
    });
    let uastc = results.iter().filter(|r| r.1).count();
    let min = results.iter().filter(|r| r.1).map(|r| r.3).fold(f64::INFINITY, f64::min);
    eprintln!("opaque textures: {}, UASTC {uastc}, min UASTC PSNR {min:.2} dB", results.len());
    for (name, is_uastc, ok, psnr) in &results {
        assert!(*ok, "{name}: lossless mismatch or alpha not 255");
        assert!(!*is_uastc || *psnr >= 40.0, "{name}: PSNR {psnr:.2} dB");
    }
    assert!(uastc >= 140, "only {uastc} opaque textures stayed UASTC");
    let carpet = results.iter().find(|r| r.0.ends_with(":ROOM_KOTATSUCARPET2003")).expect("carpet texture");
    assert!(!carpet.1, "carpet must fall back to lossless");
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn ktx2_is_linear_top_left_with_full_mip_chain() {
    let texs = corpus();
    let bad: Vec<_> = par_map(&texs, |t| {
        let ktx = encode_texture(&t.pixels, t.alpha).expect("encode");
        let reader = ktx2::Reader::new(ktx.as_slice()).expect("ktx2");
        let h = reader.header();
        let (w, ht) = (t.pixels.width, t.pixels.height);
        let expected_levels = w.max(ht).ilog2() + 1;
        let ok = h.level_count == expected_levels
            && reader.levels().count() as u32 == expected_levels
            && (h.pixel_width, h.pixel_height, h.face_count, h.layer_count) == (w, ht, 1, 0)
            && h.supercompression_scheme == Some(ktx2::SupercompressionScheme::Zstandard)
            && reader.transfer_function() == Some(ktx2::TransferFunction::Linear)
            && reader.color_primaries() == Some(ktx2::ColorPrimaries::BT709);
        (!ok).then(|| t.name.clone())
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(bad.is_empty(), "bad containers: {bad:?}");
}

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

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn encoding_is_deterministic() {
    let t = corpus().into_iter().find(|t| !t.alpha).expect("opaque texture");
    assert_eq!(encode_texture(&t.pixels, false).unwrap(), encode_texture(&t.pixels, false).unwrap());
}
