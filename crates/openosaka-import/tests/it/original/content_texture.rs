//! Imported textures against the original game.
use crate::support::base_content;
use openosaka_content::ContentStore;
use openosaka_import::original::parse_clipper;
use openosaka_import::original::pe_resource::{cursor, startup_bitmap};
use openosaka_import::original::tga::{TexturePixels, decode_tga};
use openosaka_import::source::SourcePacks;
use openosaka_import::source::catalog::PACKS;
use openosaka_testkit::original;

struct SourceTex {
    name: &'static str,
    alpha: bool,
    pixels: TexturePixels,
}

fn corpus() -> Vec<SourceTex> {
    let mut out = Vec::new();
    for pack in PACKS.iter().filter(|p| p.file.starts_with("model/texture")) {
        let sources = SourcePacks::load(&original(), &[pack.file]).expect("load texture pack");
        for entry in pack.entries {
            let tga = sources.member(pack.file, entry.name).expect("member");
            out.push(SourceTex {
                name: entry.name,
                alpha: tga[16] == 32,
                pixels: decode_tga(tga).expect("decode tga"),
            });
        }
    }
    out
}

fn par_map<T: Send>(texs: &[SourceTex], f: impl Fn(&SourceTex) -> T + Sync) -> Vec<T> {
    let chunk = texs.len().div_ceil(6).max(1);
    std::thread::scope(|s| {
        let f = &f;
        let handles: Vec<_> =
            texs.chunks(chunk).map(|c| s.spawn(move || c.iter().map(f).collect::<Vec<_>>())).collect();
        handles.into_iter().flat_map(|h| h.join().expect("worker")).collect()
    })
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
fn decodes_all_252_textures_with_valid_mip_chains() {
    let store = ContentStore::open(&base_content()).expect("open base content");
    let listed = store.list_prefix("textures/");
    assert_eq!(listed.len(), 252);

    let sources = corpus();
    assert_eq!(sources.len(), 252);

    assert!(sources.iter().any(|t| t.alpha), "corpus must contain alpha textures");
    let face1_dec = store.load_texture("OSAKA_FACE_1").expect("load OSAKA_FACE_1");
    assert!(!face1_dec.base_rgba().is_empty());

    let store_ref = &store;
    let results = par_map(&sources, |src| {
        let tex = store_ref.load_texture(src.name).unwrap_or_else(|e| panic!("load_texture {}: {e}", src.name));
        assert_eq!((tex.width, tex.height), (src.pixels.width, src.pixels.height), "{}", src.name);
        let expected_levels = (tex.width.max(tex.height).ilog2() + 1) as usize;
        assert_eq!(tex.mips.len(), expected_levels, "{}: mip count", src.name);
        assert_eq!(tex.mips[0].len(), (tex.width as usize) * (tex.height as usize) * 4, "{}: mip 0 len", src.name);
        assert_eq!(tex.base_rgba(), tex.mips[0].as_slice(), "{}", src.name);
        for (level, mip) in tex.mips.iter().enumerate() {
            let lw = (tex.width >> level).max(1) as usize;
            let lh = (tex.height >> level).max(1) as usize;
            assert_eq!(mip.len(), lw * lh * 4, "{}: mip {level} len", src.name);
        }
        if src.alpha {
            assert_eq!(tex.base_rgba(), src.pixels.rgba.as_slice(), "{}: alpha texture must be bit-exact", src.name);
            f64::INFINITY
        } else {
            assert!(
                tex.base_rgba().as_chunks::<4>().0.iter().all(|px| px[3] == 255),
                "{}: opaque texture alpha must be 255",
                src.name
            );
            let psnr = psnr_rgb(&src.pixels.rgba, tex.base_rgba());
            assert!(psnr >= 40.0, "{}: PSNR {psnr:.2} dB < 40 dB", src.name);
            psnr
        }
    });
    assert_eq!(results.len(), 252);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn ui_splash_cursors_and_clip_masks_match_original_bit_for_bit() {
    let store = ContentStore::open(&base_content()).expect("open base content");
    let orig_dir = original();
    let exe = std::fs::read(orig_dir.join("tsu_han.exe")).expect("read tsu_han.exe");
    let clipper_pack = std::fs::read(orig_dir.join("clipper/clipper00.bin")).expect("read clipper00.bin");

    let orig_splash = startup_bitmap(&exe).expect("startup_bitmap");
    let splash = store.load_splash().expect("load_splash");
    assert_eq!((splash.width, splash.height), (orig_splash.width, orig_splash.height));
    assert_eq!(splash.mips.len(), 1);
    assert_eq!(splash.base_rgba(), orig_splash.rgba.as_slice());

    for (logical, short, group) in [
        ("ui/cursor_move", "cursor_move", 138),
        ("ui/cursor_rotate", "cursor_rotate", 139),
        ("ui/cursor_pay", "cursor_pay", 141),
    ] {
        let orig_cur = cursor(&exe, group).expect("orig cursor");
        let cur = store.load_cursor(logical).expect("load_cursor by logical");
        let cur_short = store.load_cursor(short).expect("load_cursor by short name");
        assert_eq!(cur, cur_short);
        assert_eq!((cur.width, cur.height), (orig_cur.image.width, orig_cur.image.height));
        assert_eq!(
            cur.hotspot,
            (u16::try_from(orig_cur.hotspot.0).expect("hx"), u16::try_from(orig_cur.hotspot.1).expect("hy"))
        );
        assert_eq!(cur.rgba, orig_cur.image.rgba);
    }

    for size in [640u32, 800, 1200] {
        let orig_mask = parse_clipper(&clipper_pack, (size, size)).expect("parse_clipper");
        let mask = store.load_clip_mask(size).expect("load_clip_mask");
        assert_eq!((mask.width, mask.height), (orig_mask.width, orig_mask.height));
        assert_eq!(mask.rows(), orig_mask.rows(), "clip_{size} rows");
        assert_eq!(mask.rectangles((size, size)), orig_mask.rectangles((size, size)), "clip_{size} rectangles");
    }
}
