//! Mod texture and sound inputs: `modpack::convert_texture` / `convert_sound` and their wiring in `mod build`.
//! Images are generated here with the `png` encoder and WAV by hand.
use crate::hostile::{CEILING, check, cuts, damaged, damages, peak_bytes, within_ceiling};
use crate::support::mod_inputs::{Img, gradient, ktx2_format, sine, sound, texture, wav, wav_declaring};
use crate::support::modpack::{Scratch, error};
use openosaka_content::sound::decode_opus_sound;
use openosaka_content::texture::decode_ktx2_rgba;
use openosaka_testkit::crc32_reference as crc32;
use proptest::prelude::{TestCaseError, prop_assert};
use proptest::sample::select;

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[kind.as_slice(), data].concat()).to_be_bytes());
    out
}

/// A PNG that declares `width`x`height` and has no pixel data worth decoding: only a header decoder gets past it.
fn png_declaring(width: u32, height: u32) -> Vec<u8> {
    let mut header = width.to_be_bytes().to_vec();
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(png_chunk(b"IHDR", &header));
    png.extend(png_chunk(b"IDAT", &[0; 8]));
    png
}

fn decoded(opus: &[u8]) -> openosaka_content::Member {
    decode_opus_sound("test", opus).expect("the output is Ogg Opus the runtime reads")
}

fn rms(samples: &[i16]) -> f64 {
    (samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum::<f64>() / samples.len().max(1) as f64).sqrt()
}

fn sound_bytes(scratch: &Scratch, name: &str, bytes: &[u8]) -> Vec<u8> {
    sound(scratch, "sounds/x", name, bytes).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn sound_stereo(scratch: &Scratch, interleaved: &[i16]) -> openosaka_content::Member {
    decoded(&sound_bytes(scratch, "stereo.wav", &wav(2, 22_050, interleaved)))
}

/// Valid PNGs of the colour types the reader sees: RGBA, RGB and (the size of the `ui/clip_16` mask) grayscale.
fn png_seeds() -> Vec<Vec<u8>> {
    vec![
        gradient(16, 12, true).png(),
        Img::from_fn(17, 9, png::ColorType::Rgb, |x, y| [(x * 9) as u8, (y * 20) as u8, 90]).png(),
        Img::from_fn(16, 16, png::ColorType::Grayscale, |x, y| [(x * 15 + y) as u8]).png(),
    ]
}

/// Valid KTX2 files as the converter writes them: lossless RGBA with mips, UASTC with mips, and a single-channel mask.
fn ktx2_seeds() -> Vec<Vec<u8>> {
    let scratch = Scratch::new("ktx2-seeds");
    let build = |logical: &str, png: Vec<u8>| texture(&scratch, logical, "seed.png", &png).expect("a valid seed");
    let mask = Img::from_fn(16, 16, png::ColorType::Grayscale, |x, y| [(x * 15 + y) as u8]).png();
    vec![
        build("textures/x", gradient(18, 12, true).png()),
        build("textures/x", gradient(16, 16, false).png()),
        build("ui/clip_16", mask),
    ]
}

/// What the texture converter files a hostile image under; `ui/clip_16` is the mask the grayscale seeds fit.
const TEXTURE_LOGICALS: [&str; 3] = ["textures/x", "ui/x", "ui/clip_16"];

/// Converts `bytes` as `name` (its extension names the format): refused (`None`), or a KTX2 the runtime's loader reads
/// under the side cap; within the allocation ceiling either way.
fn refused_or_loadable(
    scratch: &Scratch,
    logical: &str,
    name: &str,
    bytes: &[u8],
) -> Result<Option<Vec<u8>>, TestCaseError> {
    let (result, peak) = peak_bytes(|| texture(scratch, logical, name, bytes));
    within_ceiling(peak)?;
    let Ok(ktx2) = result else { return Ok(None) };
    if logical.starts_with("ui/clip_") {
        openosaka_content::ui::decode_clip_mask(&ktx2, 16).expect("a mask the runtime loader cannot read");
    } else {
        let loaded = decode_ktx2_rgba(&ktx2).expect("a texture the runtime loader cannot read");
        prop_assert!(loaded.width <= 8192 && loaded.height <= 8192, "{}x{}", loaded.width, loaded.height);
    }
    Ok(Some(ktx2))
}

/// Valid WAVs: mono PCM16, stereo PCM16, and a WAVE_FORMAT_EXTENSIBLE float32.
fn wav_seeds() -> Vec<Vec<u8>> {
    let floats: Vec<u8> = (0..120).flat_map(|n| ((n as f32 * 0.3).sin() * 0.5).to_le_bytes()).collect();
    vec![
        wav(1, 22_050, &sine(22_050, 1, 0.001)),
        wav(2, 48_000, &sine(48_000, 2, 0.004)),
        riff_of(&fmt_extensible(3, 1, 44_100, 32), &floats),
    ]
}

/// A RIFF/WAVE file made of `(id, body, declared size)` chunks.
fn riff(chunks: &[(&[u8; 4], &[u8], u32)]) -> Vec<u8> {
    let mut out = b"RIFF\0\0\0\0WAVE".to_vec();
    for (id, body, declared) in chunks {
        out.extend_from_slice(*id);
        out.extend_from_slice(&declared.to_le_bytes());
        out.extend_from_slice(body);
    }
    let len = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&len.to_le_bytes());
    out
}

/// A mono 16-bit PCM `fmt ` body at `rate`.
fn fmt_body(rate: u32) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&1u16.to_le_bytes());
    body.extend_from_slice(&1u16.to_le_bytes());
    body.extend_from_slice(&rate.to_le_bytes());
    body.extend_from_slice(&(rate * 2).to_le_bytes());
    body.extend_from_slice(&2u16.to_le_bytes());
    body.extend_from_slice(&16u16.to_le_bytes());
    body
}

/// A WAV `fmt ` body with every field given.
fn fmt_raw(tag: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
    let align = channels * (bits / 8);
    let mut body = Vec::new();
    for value in [tag, channels] {
        body.extend_from_slice(&value.to_le_bytes());
    }
    body.extend_from_slice(&rate.to_le_bytes());
    body.extend_from_slice(&(rate * u32::from(align)).to_le_bytes());
    for value in [align, bits] {
        body.extend_from_slice(&value.to_le_bytes());
    }
    body
}

/// A WAVE_FORMAT_EXTENSIBLE `fmt ` body wrapping `sub_tag`.
fn fmt_extensible(sub_tag: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
    let mut body = fmt_raw(0xFFFE, channels, rate, bits);
    body.extend_from_slice(&22u16.to_le_bytes()); // cbSize
    body.extend_from_slice(&bits.to_le_bytes()); // valid bits
    body.extend_from_slice(&3u32.to_le_bytes()); // channel mask
    body.extend_from_slice(&sub_tag.to_le_bytes());
    body.extend_from_slice(&[0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
    body
}

fn riff_of(fmt: &[u8], data: &[u8]) -> Vec<u8> {
    riff(&[(b"fmt ", fmt, fmt.len() as u32), (b"data", data, data.len() as u32)])
}

const ZERO_RATE: &str = "sample rate 0 Hz: use a rate from 1 to 192000 Hz";

#[test]
fn png_with_alpha_and_sides_that_are_not_whole_blocks_becomes_lossless_ktx2() {
    let scratch = Scratch::new("alpha");
    let image = gradient(30, 24, true);
    let out = texture(&scratch, "textures/skin", "skin.png", &image.png()).expect("convert");
    let (format, levels) = ktx2_format(&out);
    assert_eq!(format, Some(ktx2::Format::R8G8B8A8_UNORM));
    assert_eq!(levels, 5, "full mip chain of 30x24");
    let texture = decode_ktx2_rgba(&out).expect("the runtime loader reads it");
    assert_eq!((texture.width, texture.height), (30, 24));
    assert_eq!(texture.base_rgba(), image.data.as_slice(), "every texel is exact");
}

#[test]
fn png_with_alpha_is_compressed_when_it_looks_the_same() {
    use openosaka_content::{TextureImage, TextureLevels};
    let scratch = Scratch::new("alpha-bc7");
    // A disc with a soft edge in the middle of empty space, as a sprite is drawn.
    let disc = Img::from_fn(64, 48, png::ColorType::Rgba, |x, y| {
        let from_middle = (x as f32 - 31.5).hypot(y as f32 - 23.5);
        [200, 120, 60, ((18.0 - from_middle) * 40.0).clamp(0.0, 255.0) as u8]
    });
    let out = texture(&scratch, "textures/disc", "disc.png", &disc.png()).expect("convert");
    assert_eq!(ktx2_format(&out).0, None, "UASTC has no VkFormat");
    let decoded = decode_ktx2_rgba(&out).expect("the runtime loader reads it");
    let alpha = |rgba: &[u8], x: usize, y: usize| rgba[(y * 64 + x) * 4 + 3];
    assert_eq!(alpha(decoded.base_rgba(), 0, 0), 0, "empty space stays empty");
    assert_eq!(alpha(decoded.base_rgba(), 31, 23), 255, "the middle stays opaque");
    for (index, (made, drawn)) in decoded.base_rgba().iter().zip(&disc.data).skip(3).step_by(4).enumerate() {
        assert!(made.abs_diff(*drawn) <= 16, "texel {index}: alpha {made} for {drawn}");
    }
    let image = TextureImage::from_ktx2(out).expect("loader");
    assert!(image.alpha, "the runtime still draws it as a texture with alpha");
    assert_eq!(image.transcode_bc7(TextureLevels::Base).expect("transcodes").mips[0].len(), 16 * 12 * 16);

    // One texel of unrelated colour and alpha beside the other: no block format holds it, and empty space around it
    // must not hide that.
    let noise = |x: u32, y: u32| (x * 7919 + y * 104_729).wrapping_mul(2_654_435_761).to_le_bytes();
    let speckled = Img::from_fn(64, 64, png::ColorType::Rgba, |x, y| if x < 8 && y < 8 { noise(x, y) } else { [0; 4] });
    let out = texture(&scratch, "textures/noise", "noise.png", &speckled.png()).expect("convert");
    assert_eq!(ktx2_format(&out).0, Some(ktx2::Format::R8G8B8A8_UNORM), "noise stays lossless");
    assert_eq!(decode_ktx2_rgba(&out).expect("loader").base_rgba(), speckled.data.as_slice());
}

#[test]
fn png_keeps_its_pixels_and_the_extension_is_matched_without_regard_to_case() {
    let scratch = Scratch::new("lossless");
    let image = gradient(18, 12, true);
    let bytes = image.png();
    for name in ["x.png", "X.PNG"] {
        let out = texture(&scratch, "textures/x", name, &bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(decode_ktx2_rgba(&out).expect("loader").base_rgba(), image.data.as_slice(), "{name}");
    }
}

#[test]
fn opaque_png_becomes_uastc_ktx2_with_mips() {
    let scratch = Scratch::new("opaque");
    let rgb = Img::from_fn(64, 48, png::ColorType::Rgb, |x, y| [(x * 4) as u8, (y * 5) as u8, 140]);
    let out = texture(&scratch, "textures/photo", "photo.png", &rgb.png()).expect("convert");
    let (format, levels) = ktx2_format(&out);
    assert_eq!(format, None, "UASTC has no VkFormat");
    assert_eq!(levels, 7, "full mip chain of 64x48");
    let decoded = decode_ktx2_rgba(&out).expect("the runtime loader reads it");
    assert_eq!((decoded.width, decoded.height, decoded.mips.len()), (64, 48, 7));
    assert!(decoded.base_rgba().as_chunks::<4>().0.iter().all(|texel| texel[3] == 255));
    // A size that is not a multiple of 4 takes the same road.
    let odd = Img::from_fn(37, 21, png::ColorType::Rgb, |x, y| [(x * 6) as u8, (y * 11) as u8, 90]).png();
    let decoded =
        decode_ktx2_rgba(&texture(&scratch, "textures/odd", "odd.png", &odd).expect("convert odd")).expect("loader");
    assert_eq!((decoded.width, decoded.height), (37, 21));
    // An RGBA PNG whose texels are all opaque is opaque too (the runtime decides alpha from the texels).
    let opaque = gradient(32, 32, false).png();
    assert_eq!(ktx2_format(&texture(&scratch, "textures/o", "o.png", &opaque).expect("convert")).0, None);
}

#[test]
fn a_uastc_mod_texture_transcodes_to_bc7_blocks_when_its_sides_are_whole_blocks() {
    use openosaka_content::{TextureImage, TextureLevels};
    let scratch = Scratch::new("bc7");
    let blocks = |side: u32| u64::from(side.div_ceil(4));
    let rgb = Img::from_fn(64, 48, png::ColorType::Rgb, |x, y| [(x * 4) as u8, (y * 5) as u8, 140]);
    let image = TextureImage::from_ktx2(texture(&scratch, "textures/photo", "photo.png", &rgb.png()).expect("convert"))
        .expect("the runtime loader reads it");
    assert!(image.can_transcode_bc7());
    let chain = image.transcode_bc7(TextureLevels::Chain).expect("the chain transcodes");
    assert_eq!((chain.width, chain.height, chain.mips.len()), (64, 48, 7));
    for (level, mip) in chain.mips.iter().enumerate() {
        let (w, h) = ((64u32 >> level).max(1), (48u32 >> level).max(1));
        assert_eq!(mip.len() as u64, blocks(w) * blocks(h) * 16, "level {level} is {w}x{h} texels in 16-byte blocks");
    }
    let base = image.transcode_bc7(TextureLevels::Base).expect("level 0 transcodes");
    assert_eq!(base.mips, &chain.mips[..1], "level 0 is the same blocks with or without the rest of the chain");

    // A side that is not a multiple of 4 stays RGBA8, and so does a lossless texture.
    let odd = Img::from_fn(37, 21, png::ColorType::Rgb, |x, y| [(x * 6) as u8, (y * 11) as u8, 90]).png();
    let odd = TextureImage::from_ktx2(texture(&scratch, "textures/odd", "odd.png", &odd).expect("convert odd"))
        .expect("loader");
    assert!(!odd.can_transcode_bc7() && odd.transcode_bc7(TextureLevels::Base).is_err());
    let alpha = gradient(30, 24, true).png();
    let alpha = TextureImage::from_ktx2(texture(&scratch, "textures/skin", "skin.png", &alpha).expect("convert"))
        .expect("loader");
    assert!(!alpha.can_transcode_bc7());
}

#[test]
fn ui_images_keep_exact_pixels_in_one_level_and_clip_masks_are_single_channel() {
    let scratch = Scratch::new("ui");
    let image = gradient(30, 20, true);
    let png = image.png();
    let out = texture(&scratch, "ui/splash", "splash.png", &png).expect("convert");
    assert_eq!(ktx2_format(&out), (Some(ktx2::Format::R8G8B8A8_UNORM), 1));
    assert_eq!(decode_ktx2_rgba(&out).expect("loader").base_rgba(), image.data.as_slice());

    let mask =
        Img::from_fn(640, 640, png::ColorType::Grayscale, |x, y| [if (x / 64 + y / 64) % 2 == 0 { 255 } else { 0 }]);
    let out = texture(&scratch, "ui/clip_640", "clip_640.png", &mask.png()).expect("convert mask");
    assert_eq!(ktx2_format(&out), (Some(ktx2::Format::R8_UNORM), 1));
    openosaka_content::ui::decode_clip_mask(&out, 640).expect("the runtime mask loader reads it");
    // A mask of another size than its name says is refused with the runtime's message.
    let wrong = Img::from_fn(10, 10, png::ColorType::Grayscale, |_, _| [0]).png();
    texture(&scratch, "ui/clip_800", "clip_800.png", &wrong).expect_err("mask size");
}

#[test]
fn a_ktx2_whose_descriptor_the_reader_cannot_open_is_refused() {
    // A descriptor byte of 255 overflows the reader's NonZeroU8 conversion and would abort a release build.
    // The first basic block's descriptor starts 16 bytes after the DFD offset (header word at 48).
    let scratch = Scratch::new("ktx2-dimensions");
    let valid = texture(&scratch, "textures/x", "seed.png", &gradient(16, 16, false).png()).expect("a valid seed");
    let dfd = u32::from_le_bytes(valid[48..52].try_into().expect("four bytes")) as usize;
    for dimension in 0..4 {
        let mut hostile = valid.clone();
        hostile[dfd + 16 + dimension] = 255;
        for logical in ["textures/x", "ui/x", "ui/clip_16"] {
            texture(&scratch, logical, "hostile.ktx2", &hostile)
                .expect_err(&format!("{logical}, dimension {dimension} is refused"));
        }
    }
}

#[test]
fn extension_content_mismatch_and_unknown_extensions_rejected() {
    let scratch = Scratch::new("mismatch");
    let png = gradient(16, 16, false).png();
    let wav_bytes = wav(1, 8000, &sine(8000, 1, 0.1));
    let message = error(texture(&scratch, "textures/x", "a.png", &wav_bytes));
    assert!(message.contains("does not match the content"), "{message}");
    error(texture(&scratch, "textures/x", "b.png", b"this is not an image"));
    let unknown = error(texture(&scratch, "textures/x", "k.gif", &png));
    assert!(unknown.contains(".gif") && unknown.contains("convert"), "{unknown}");

    error(sound(&scratch, "sounds/x", "a.wav", &png));
    error(sound(&scratch, "sounds/x", "b.wav", b"this is not a sound"));
    let unknown = error(sound(&scratch, "sounds/x", "c.xyz", &wav_bytes));
    assert!(unknown.contains(".xyz") && unknown.contains("convert"), "{unknown}");
}

#[test]
fn texture_over_the_side_cap_is_refused_from_the_header() {
    let scratch = Scratch::new("huge");
    // A real image one texel over the side cap of a mod texture (8192, what common GPUs can sample).
    let wide = Img::blank(16385, 1).png();
    let message = error(texture(&scratch, "textures/x", "wide.png", &wide));
    assert!(message.contains("16385x1") && message.contains("8192"), "{message}");
    // A header that declares 100000x100000 and has nothing to decode: refused from the header alone.
    let message = error(texture(&scratch, "textures/x", "huge.png", &png_declaring(100_000, 100_000)));
    assert!(message.contains("100000x100000") && message.contains("8192"), "{message}");
    // A declared 16384 side is over the mod cap and is refused from the PNG header.
    let message = error(texture(&scratch, "textures/x", "big.png", &png_declaring(16384, 16384)));
    assert!(message.contains("16384x16384") && message.contains("8192"), "{message}");
    // Zero-sized.
    error(texture(&scratch, "textures/x", "zero.png", &png_declaring(0, 10)));
}

#[test]
fn texture_side_cap_is_8192() {
    let scratch = Scratch::new("side-cap");
    let at_cap = Img::blank(8192, 1).png();
    let out = texture(&scratch, "textures/x", "cap.png", &at_cap).expect("8192 passes");
    let decoded = openosaka_content::texture::decode_ktx2_rgba(&out).expect("runtime loads it");
    assert_eq!((decoded.width, decoded.height), (8192, 1));
    for (name, image) in [("wide.png", Img::blank(8193, 1)), ("tall.png", Img::blank(1, 8193))] {
        let bytes = image.png();
        let message = error(texture(&scratch, "textures/x", name, &bytes));
        assert!(message.contains("8193") && message.contains("8192"), "{name}: {message}");
    }
    // A KTX2 input is held to the same cap (the runtime loader alone would take it up to 16384).
    let tall = Img::blank(1, 8192).png();
    let ktx2 = texture(&scratch, "textures/x", "tall.png", &tall).expect("8192 tall passes");
    texture(&scratch, "textures/y", "tall.ktx2", &ktx2).expect("a KTX2 at the cap passes");
}

#[test]
fn wav_22050_mono_resampled_to_48k_opus() {
    let scratch = Scratch::new("wav");
    let samples = sine(22_050, 1, 0.5);
    let out = sound(&scratch, "sounds/beep", "beep.wav", &wav(1, 22_050, &samples)).expect("convert");
    let sound = decoded(&out);
    assert_eq!((sound.channels, sound.sample_rate), (1, 48_000));
    assert_eq!(sound.samples.len(), 24_000, "round(11025 * 48000 / 22050) frames");
    assert!(rms(&sound.samples) > 4_000.0, "the tone survived: rms {}", rms(&sound.samples));
    // Stereo keeps two channels and the 128 kbps rate (a larger file than the same sound in mono).
    let stereo: Vec<i16> = samples.iter().flat_map(|&s| [s, s / 2]).collect();
    let both = sound_stereo(&scratch, &stereo);
    assert_eq!(both.channels, 2);
    assert_eq!(both.samples.len(), 48_000);
    // 48 kHz input is not resampled.
    let same = decoded(&sound_bytes(&scratch, "same.wav", &wav(1, 48_000, &sine(48_000, 1, 0.25))));
    assert_eq!(same.samples.len(), 12_000);
}

#[test]
fn three_channel_wav_rejected() {
    let scratch = Scratch::new("three");
    let message = error(sound(&scratch, "sounds/x", "three.wav", &wav(3, 22_050, &sine(22_050, 3, 0.2))));
    assert!(message.contains("channels"), "{message}");
    // Six channels as well.
    error(sound(&scratch, "sounds/x", "six.wav", &wav(6, 22_050, &sine(22_050, 6, 0.1))));
}

#[test]
fn sound_duration_limit_refuses_longer_inputs_from_the_header() {
    let scratch = Scratch::new("long");
    let message = error(sound(&scratch, "sounds/x", "long.wav", &wav(1, 1_000, &sine(1_000, 1, 601.0))));
    assert!(message.contains("601.0 s") && message.contains("10-minute"), "{message}");
    // The header alone is enough: 96 kHz stereo claiming 20 minutes of data that is not there.
    let message = error(sound(
        &scratch,
        "sounds/x",
        "claim.wav",
        &wav_declaring(2, 96_000, &sine(96_000, 2, 0.1), Some(96_000 * 1_200)),
    ));
    assert!(message.contains("10-minute"), "{message}");
}

#[test]
fn a_png_cut_short_is_refused() {
    // Cut anywhere before the closing `IEND` chunk (12 bytes): the pixels are incomplete or the stream is unfinished.
    let seeds: Vec<Vec<u8>> = png_seeds().iter().map(|png| png[..png.len() - 12].to_vec()).collect();
    let scratch = Scratch::new("png-cut");
    check(500, cuts(&seeds), |(seed, len)| {
        let result = texture(&scratch, "textures/x", "cut.png", &seeds[seed][..len]);
        prop_assert!(result.is_err(), "a prefix of {len} of {} bytes was accepted", seeds[seed].len());
        Ok(())
    });
}

#[test]
fn a_damaged_png_is_refused_or_converted_to_a_texture_the_runtime_reads() {
    let seeds = png_seeds();
    let scratch = Scratch::new("png-damaged");
    check(400, (select(TEXTURE_LOGICALS.to_vec()), damages(&seeds)), |(logical, case)| {
        refused_or_loadable(&scratch, logical, "damaged.png", &damaged(&seeds, &case)).map(drop)
    });
}

#[test]
fn a_damaged_ktx2_is_refused_or_kept_as_it_is() {
    let seeds = ktx2_seeds();
    let scratch = Scratch::new("ktx2-damaged");
    check(1_000, (select(TEXTURE_LOGICALS.to_vec()), damages(&seeds)), |(logical, case)| {
        let bytes = damaged(&seeds, &case);
        if let Some(kept) = refused_or_loadable(&scratch, logical, "damaged.ktx2", &bytes)? {
            prop_assert!(kept == bytes, "an accepted KTX2 is copied unchanged");
        }
        Ok(())
    });
}

#[test]
fn a_wav_cut_short_is_refused() {
    let seeds = wav_seeds();
    let scratch = Scratch::new("wav-cut");
    check(500, cuts(&seeds), |(seed, len)| {
        let result = sound(&scratch, "sounds/x", "cut.wav", &seeds[seed][..len]);
        prop_assert!(result.is_err(), "a prefix of {len} of {} bytes was accepted", seeds[seed].len());
        Ok(())
    });
}

#[test]
fn a_damaged_wav_is_refused_or_converted_to_an_opus_the_runtime_reads() {
    let seeds = wav_seeds();
    let scratch = Scratch::new("wav-damaged");
    check(500, damages(&seeds), |case| {
        let (result, peak) = peak_bytes(|| sound(&scratch, "sounds/x", "damaged.wav", &damaged(&seeds, &case)));
        within_ceiling(peak)?;
        if let Ok(opus) = result {
            decoded(&opus);
        }
        Ok(())
    });
}

#[test]
fn a_damaged_opus_is_refused_or_kept_as_it_is() {
    let scratch = Scratch::new("opus-damaged");
    let seed = sound(&scratch, "sounds/x", "seed.wav", &wav(1, 48_000, &sine(48_000, 1, 0.1))).expect("a valid seed");
    let seeds = vec![seed];
    check(1_000, damages(&seeds), |case| {
        let bytes = damaged(&seeds, &case);
        let (result, peak) = peak_bytes(|| sound(&scratch, "sounds/x", "damaged.opus", &bytes));
        within_ceiling(peak)?;
        if let Ok(kept) = result {
            prop_assert!(kept == bytes, "an accepted Opus file is copied unchanged");
            decoded(&kept);
        }
        Ok(())
    });
}

#[test]
fn sample_rate_above_192k_rejected_from_the_header() {
    let scratch = Scratch::new("rate");
    // A WAV that claims a long duration at a huge rate with nothing behind the header: ten minutes of it would be ~786 M samples.
    let message = error(sound(
        &scratch,
        "sounds/x",
        "huge.wav",
        &wav_declaring(2, 655_350, &sine(8_000, 2, 0.01), Some(655_350 * 600)),
    ));
    assert!(message.contains("655350 Hz"), "{message}");
    // Rate zero is refused from the header (a release build aborts on a panic).
    let message = error(sound(&scratch, "sounds/x", "zero.wav", &wav(1, 0, &sine(8_000, 1, 0.1))));
    assert_eq!(message, "sample rate 0 Hz: use a rate from 1 to 192000 Hz");
    let message = error(sound(&scratch, "sounds/x", "over.wav", &wav(1, 192_001, &sine(8_000, 1, 0.1))));
    assert_eq!(message, "sample rate 192001 Hz: use a rate from 1 to 192000 Hz");
}

#[test]
fn malformed_riff_is_refused_without_panicking() {
    let scratch = Scratch::new("riff");
    // The rate is found past a chunk of odd size (padded to even).
    let odd = riff(&[(b"LIST", b"abc\0", 3), (b"fmt ", &fmt_body(0), 16), (b"data", &[0; 4], 4)]);
    assert_eq!(error(sound(&scratch, "sounds/x", "odd.wav", &odd)), ZERO_RATE);
    // A `fmt ` that claims more than the file has, cut inside the rate, too short, empty: truncated or corrupt.
    let huge_size = riff(&[(b"fmt ", &fmt_body(22_050), u32::MAX)]);
    assert!(error(sound(&scratch, "sounds/x", "huge-size.wav", &huge_size)).contains("truncated"));
    let cut = riff(&[(b"fmt ", &fmt_body(22_050)[..6], 16)]);
    assert!(error(sound(&scratch, "sounds/x", "cut-fmt.wav", &cut)).contains("truncated"));
    let short = riff(&[(b"fmt ", &fmt_body(22_050)[..4], 4), (b"data", &[0; 4], 4)]);
    assert!(error(sound(&scratch, "sounds/x", "short-fmt.wav", &short)).contains("too short"));
    let no_body = riff(&[(b"fmt ", &[], 16)]);
    assert!(error(sound(&scratch, "sounds/x", "empty-fmt.wav", &no_body)).contains("truncated"));
    // A chunk that runs past the file before any `fmt `, a chunk header cut in half, no chunks, a 7-byte file.
    let big_first = riff(&[(b"JUNK", b"xx", u32::MAX), (b"fmt ", &fmt_body(22_050), 16)]);
    assert!(error(sound(&scratch, "sounds/x", "big-first.wav", &big_first)).contains("truncated"));
    let mut half_header = riff(&[(b"JUNK", b"", 0)]);
    half_header.extend_from_slice(b"fmt \x10\0");
    assert!(error(sound(&scratch, "sounds/x", "half-header.wav", &half_header)).contains("truncated"));
    assert!(error(sound(&scratch, "sounds/x", "only-riff.wav", b"RIFF\0\0\0\0WAVE")).contains("missing"));
    assert!(error(sound(&scratch, "sounds/x", "tiny.wav", b"RIFF\0\0\0")).contains("RIFF"));
    // `data` missing, `data` twice, `data` not a whole number of frames, `data` cut.
    let good = fmt_raw(1, 2, 48_000, 16);
    assert!(error(sound(&scratch, "sounds/x", "no-data.wav", &riff(&[(b"fmt ", &good, 16)]))).contains("`data`"));
    let twice = riff(&[(b"fmt ", &good, 16), (b"data", &[0; 8], 8), (b"data", &[0; 8], 8)]);
    assert!(error(sound(&scratch, "sounds/x", "two-data.wav", &twice)).contains("more than one `data` chunk"));
    assert!(
        error(sound(&scratch, "sounds/x", "ragged.wav", &riff_of(&good, &[0; 6]))).contains("whole number of frames")
    );
    assert!(
        error(sound(&scratch, "sounds/x", "cut-data.wav", &riff(&[(b"fmt ", &good, 16), (b"data", &[0; 8], 4000)])))
            .contains("truncated")
    );
    // Formats outside the supported list: ADPCM-like tag, 12 bits, 64-bit float, 16-bit float.
    for (name, fmt) in [
        ("tag2.wav", fmt_raw(2, 1, 48_000, 16)),
        ("bits12.wav", fmt_raw(1, 1, 48_000, 12)),
        ("f64.wav", fmt_raw(3, 1, 48_000, 64)),
        ("f16.wav", fmt_raw(3, 1, 48_000, 16)),
    ] {
        let message = error(sound(&scratch, "sounds/x", name, &riff_of(&fmt, &[0; 16])));
        assert!(message.contains("unsupported WAV format"), "{name}: {message}");
    }
    // An unknown extensible sub-format.
    let mut odd_guid = fmt_extensible(1, 1, 48_000, 16);
    let last = odd_guid.len() - 1;
    odd_guid[last] ^= 0xFF;
    assert!(
        error(sound(&scratch, "sounds/x", "guid.wav", &riff_of(&odd_guid, &[0; 4])))
            .contains("unknown extensible WAV subformat")
    );
    // Inconsistent block alignment.
    let mut bad_align = fmt_raw(1, 2, 48_000, 16);
    bad_align[12] = 7;
    assert!(error(sound(&scratch, "sounds/x", "align.wav", &riff_of(&bad_align, &[0; 8]))).contains("block alignment"));
}

#[test]
fn duplicate_fmt_chunk_with_rate_zero_second_is_refused() {
    let scratch = Scratch::new("dupfmt");
    // A second `fmt ` (here with rate 0) is refused, never parsed.
    let data = [0u8; 8];
    let fmt = fmt_raw(1, 1, 22_050, 16);
    let zero = fmt_raw(1, 1, 0, 16);
    let file = riff(&[(b"fmt ", &fmt, 16), (b"fmt ", &zero, 16), (b"data", &data, 8)]);
    assert!(error(sound(&scratch, "sounds/x", "dup.wav", &file)).contains("more than one `fmt ` chunk"));
    // Also with the rate-0 one first, or with `data` between them.
    let file = riff(&[(b"fmt ", &zero, 16), (b"fmt ", &fmt, 16), (b"data", &data, 8)]);
    assert_eq!(error(sound(&scratch, "sounds/x", "dup0.wav", &file)), ZERO_RATE);
    let file = riff(&[(b"fmt ", &fmt, 16), (b"data", &data, 8), (b"fmt ", &zero, 16)]);
    assert!(error(sound(&scratch, "sounds/x", "dup-after.wav", &file)).contains("more than one `fmt ` chunk"));
}

#[test]
fn bytes_before_the_riff_header_are_refused() {
    let scratch = Scratch::new("junk");
    let zero_rate_wav = wav(1, 0, &sine(8_000, 1, 0.1));
    for (label, content) in [
        ("rate-0 WAV", [b"JUNK".as_slice(), &zero_rate_wav].concat()),
        ("good WAV", [b"JUNK".as_slice(), &wav(1, 22_050, &sine(22_050, 1, 0.1))].concat()),
        ("rate-0 WAV after 1 KiB", [vec![0u8; 1024], zero_rate_wav.clone()].concat()),
    ] {
        let message = error(sound(&scratch, "sounds/x", "junk.wav", &content));
        assert!(message.contains("must appear at the start"), "{label}: {message}");
    }
}

#[test]
fn wav_8_24_32_bit_float_and_extensible_convert() {
    let scratch = Scratch::new("wavformats");
    let tone: Vec<f64> =
        (0..12_000).map(|n| (f64::from(n) * 440.0 * std::f64::consts::TAU / 48_000.0).sin() * 0.4).collect();
    let build = |tag: u16, bits: u16, extensible: bool| -> Vec<u8> {
        let data: Vec<u8> = tone
            .iter()
            .flat_map(|&v| match (tag, bits) {
                (3, _) => (v as f32).to_le_bytes().to_vec(),
                (_, 8) => vec![((v * 127.0) as i8 as u8).wrapping_add(128)],
                (_, 16) => ((v * 32767.0) as i16).to_le_bytes().to_vec(),
                (_, 24) => ((v * 8_388_607.0) as i32).to_le_bytes()[..3].to_vec(),
                _ => ((v * 2_147_483_647.0) as i32).to_le_bytes().to_vec(),
            })
            .collect();
        let fmt = if extensible { fmt_extensible(tag, 1, 48_000, bits) } else { fmt_raw(tag, 1, 48_000, bits) };
        riff(&[(b"fmt ", &fmt, fmt.len() as u32), (b"data", &data, data.len() as u32)])
    };
    for (label, bytes) in [
        ("8 bit", build(1, 8, false)),
        ("16 bit", build(1, 16, false)),
        ("24 bit", build(1, 24, false)),
        ("32 bit", build(1, 32, false)),
        ("float32", build(3, 32, false)),
        ("extensible 16 bit", build(1, 16, true)),
        ("extensible 24 bit", build(1, 24, true)),
        ("extensible float32", build(3, 32, true)),
    ] {
        let sound = decoded(&sound_bytes(&scratch, &format!("{}.wav", label.replace(' ', "-")), &bytes));
        assert_eq!((sound.channels, sound.sample_rate, sound.samples.len()), (1, 48_000, 12_000), "{label}");
        // 0.4 of full scale is an rms of ~9 300; Opus keeps it within a wide band.
        let level = rms(&sound.samples);
        assert!((6_000.0..12_000.0).contains(&level), "{label}: rms {level}");
    }
    // Chunks other than `fmt `/`data` (a LIST of odd size before and a `fact` after) and `data` before `fmt ` are fine.
    let fmt = fmt_raw(1, 1, 48_000, 16);
    let data: Vec<u8> = tone.iter().flat_map(|&v| ((v * 32767.0) as i16).to_le_bytes()).collect();
    let odd = riff(&[
        (b"LIST", b"abc\0", 3),
        (b"data", &data, data.len() as u32),
        (b"fmt ", &fmt, 16),
        (b"fact", &[0; 4], 4),
    ]);
    assert_eq!(decoded(&sound_bytes(&scratch, "odd.wav", &odd)).samples.len(), 12_000);
}

#[test]
fn rate_192k_still_converts() {
    let scratch = Scratch::new("rate192");
    let out = sound(&scratch, "sounds/x", "hi.wav", &wav(2, 192_000, &sine(192_000, 2, 0.25)))
        .expect("192 kHz is the limit, not over it");
    let sound = decoded(&out);
    assert_eq!((sound.channels, sound.sample_rate), (2, 48_000));
    assert_eq!(sound.samples.len() / 2, 12_000);
}

#[test]
fn a_one_hertz_sound_does_not_plan_a_giant_resampler() {
    // The resampler block must not scale with the rate ratio: 1 Hz would otherwise plan a 49-million-point FFT.
    let scratch = Scratch::new("one-hertz");
    let (result, peak) = peak_bytes(|| sound(&scratch, "sounds/x", "slow.wav", &wav(1, 1, &sine(22_050, 1, 0.001))));
    result.expect("22 s is under the cap");
    assert!(peak <= CEILING, "the conversion held {peak} bytes at once");
}
