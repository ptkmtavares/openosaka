//! Mod texture inputs (`.ktx2`, `.png`) -> the KTX2 the runtime reads.
//!
//! The extension picks the decoder and the content must be of that format (a `.png` that is not a PNG is refused).
//! Size limits are the runtime's decode budget (`MAX_DECODED_BYTES`) and a side cap of [`MOD_MAX_DIMENSION`] (8192, below
//! the loader's `MAX_DIMENSION` because many GPUs cap `max_texture_dimension_2d` at 8192 and an upload failure after
//! the world was assembled cannot fall back); they are checked from the header, before any pixel is decoded. Every result is proven with the runtime's own KTX2 loader.
//!
//! Pixels are the decoded 8-bit RGBA of the file (colour profiles, gamma chunks and 16-bit depth are dropped; only the
//! first frame of an animation is read). Under `textures/` the importer's rule applies: any texel with alpha below 255
//! (the runtime's own test) gives lossless `R8G8B8A8` with a full mip chain, otherwise UASTC LDR with mips (lossless
//! when UASTC would be below 40 dB). Under `ui/` the pixels are used exactly: lossless, one level; `ui/clip_<size>`
//! is the single-channel mask, taken from the luminance of the image.

use super::reject;
use crate::texture::{encode_lossless_r8_no_mips, encode_lossless_rgba_no_mips, encode_texture};
use crate::{ImportError, Result};
use openosaka_content::texture::{MAX_DECODED_BYTES, decode_ktx2_rgba};
use openosaka_content::ui::decode_clip_mask;
use openosaka_formats::tga::TexturePixels;
use std::io::Cursor;
use std::path::Path;

/// Largest side of a mod texture, in pixels. Below the loader's `MAX_DIMENSION` because many GPUs cap
/// `max_texture_dimension_2d` at 8192, and an upload failure after the world was assembled cannot fall back.
pub(super) const MOD_MAX_DIMENSION: u32 = 8192;
/// Alpha of a fully opaque texel. Any texel below it makes a `textures/` image lossless (the runtime's own rule).
const OPAQUE_ALPHA: u8 = 255;
/// The eight bytes every PNG file starts with.
const PNG_SIGNATURE: [u8; 8] = *b"\x89PNG\r\n\x1a\n";
/// Prefix of a `ui/clip_<size>` name, matched case-insensitively.
const CLIP_PREFIX: &str = "clip_";
/// Bytes per RGBA8 texel.
const RGBA_BYTES: u64 = 4;
/// BT.601 luma weights in 1/256 units: 0.299, 0.587 and 0.114 scaled by 256; they sum to 256.
const LUMA_R: u32 = 77;
const LUMA_G: u32 = 150;
const LUMA_B: u32 = 29;
/// Rounding term added before the shift: half of 256.
const LUMA_ROUNDING: u32 = 128;
/// Shift that divides the weighted sum back by 256.
const LUMA_SHIFT: u32 = 8;

/// What the runtime does with the image, by the folder of its logical name.
#[derive(Clone, Copy)]
enum Kind {
    /// `textures/<name>`: mipmapped, UASTC unless it has alpha.
    Texture,
    /// `ui/<name>`: exact pixels, one level.
    Ui,
    /// `ui/clip_<size>`: single channel, one level.
    ClipMask(u32),
}

impl Kind {
    fn of(logical: &str) -> Self {
        let Some((dir, name)) = logical.split_once('/') else { return Self::Texture };
        if !dir.eq_ignore_ascii_case("ui") {
            return Self::Texture;
        }
        match name
            .get(..CLIP_PREFIX.len())
            .filter(|prefix| prefix.eq_ignore_ascii_case(CLIP_PREFIX))
            .and_then(|_| name[CLIP_PREFIX.len()..].parse::<u32>().ok())
        {
            Some(size) => Self::ClipMask(size),
            None => Self::Ui,
        }
    }
}

/// Converts the texture file `file` (format by its extension) to the KTX2 of the logical resource `logical`
/// (`textures/<name>` or `ui/<name>`, without extension).
pub fn convert_texture(logical: &str, file: &Path) -> Result<Vec<u8>> {
    let ext = file.extension().and_then(|ext| ext.to_str()).unwrap_or_default().to_ascii_lowercase();
    let bytes = std::fs::read(file).map_err(|e| reject(format!("{}: {e}", file.display())))?;
    convert_texture_bytes(logical, &ext, &bytes)
}

/// [`convert_texture`] on bytes already read; `ext` is lowercase, without the dot.
pub(super) fn convert_texture_bytes(logical: &str, ext: &str, bytes: &[u8]) -> Result<Vec<u8>> {
    let kind = Kind::of(logical);
    if ext == "ktx2" {
        validate(kind, bytes)?;
        return Ok(bytes.to_vec());
    }
    if ext != "png" {
        return Err(reject(format!(
            "unsupported image extension: .{ext} (accepted: .png, .ktx2; convert the image to PNG)"
        )));
    }
    let image = decode(bytes)?;
    let ktx2 = match kind {
        Kind::Texture => {
            let has_alpha = image.rgba.as_chunks::<4>().0.iter().any(|texel| texel[3] != OPAQUE_ALPHA);
            encode_texture(&TexturePixels { width: image.width, height: image.height, rgba: image.rgba }, has_alpha)?
        }
        Kind::Ui => encode_lossless_rgba_no_mips(image.width, image.height, &image.rgba)?,
        Kind::ClipMask(_) => {
            let luma: Vec<u8> = image
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .map(|texel| {
                    ((LUMA_R * u32::from(texel[0])
                        + LUMA_G * u32::from(texel[1])
                        + LUMA_B * u32::from(texel[2])
                        + LUMA_ROUNDING)
                        >> LUMA_SHIFT) as u8
                })
                .collect();
            encode_lossless_r8_no_mips(image.width, image.height, &luma)?
        }
    };
    validate(kind, &ktx2)
        .map_err(|e| ImportError::Contract(format!("generated KTX2 failed the game loader's validation: {e}")))?;
    Ok(ktx2)
}

/// The runtime's own loaders accept it.
fn validate(kind: Kind, ktx2: &[u8]) -> Result<()> {
    match kind {
        Kind::ClipMask(size) => decode_clip_mask(ktx2, size).map(drop).map_err(|e| reject(e.to_string())),
        Kind::Texture | Kind::Ui => {
            let texture = decode_ktx2_rgba(ktx2).map_err(|e| reject(e.to_string()))?;
            if texture.width > MOD_MAX_DIMENSION || texture.height > MOD_MAX_DIMENSION {
                return Err(reject(format!(
                    "texture {}x{}: each side must be between 1 and {MOD_MAX_DIMENSION} pixels",
                    texture.width, texture.height
                )));
            }
            Ok(())
        }
    }
}

struct Rgba8 {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// Bytes of the RGBA levels a `textures/` image decodes to with its full mip chain (what the runtime budgets).
fn decoded_bytes(width: u32, height: u32, mips: bool) -> u64 {
    let (mut w, mut h) = (u64::from(width), u64::from(height));
    let mut total = w * h * RGBA_BYTES;
    while mips && (w > 1 || h > 1) {
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        total += w * h * RGBA_BYTES;
    }
    total
}

fn decode(bytes: &[u8]) -> Result<Rgba8> {
    if !bytes.starts_with(&PNG_SIGNATURE) {
        return Err(reject("the .png extension does not match the content, which is not a PNG file"));
    }
    let invalid = |e: png::DecodingError| reject(format!("invalid or truncated PNG: {e}"));
    // The limit bounds the decoder's own buffers (a row, the unfiltering window); the pixels are allocated below, after the checks.
    let limits = png::Limits { bytes: usize::try_from(MAX_DECODED_BYTES).unwrap_or(usize::MAX) };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
    let (width, height) = decoder.read_header_info().map_err(invalid)?.size();
    if width == 0 || height == 0 || width > MOD_MAX_DIMENSION || height > MOD_MAX_DIMENSION {
        return Err(reject(format!(
            "image {width}x{height}: each side must be between 1 and {MOD_MAX_DIMENSION} pixels"
        )));
    }
    // Over-budget images are refused here, from the header: nothing is allocated for them.
    if decoded_bytes(width, height, true) > MAX_DECODED_BYTES {
        return Err(reject(format!(
            "decoded image {width}x{height} exceeds the {} MiB limit",
            MAX_DECODED_BYTES >> 20
        )));
    }
    // Palette, tRNS, grayscale and 16-bit inputs become 8-bit with an alpha channel: RGBA, or gray + alpha.
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(invalid)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| reject(format!("decoded image {width}x{height} does not fit in memory")))?;
    let mut rgba = vec![0; size];
    let frame = reader.next_frame(&mut rgba).map_err(invalid)?;
    rgba.truncate(frame.buffer_size());
    match frame.color_type {
        png::ColorType::Rgba => {}
        png::ColorType::GrayscaleAlpha => {
            rgba = rgba.as_chunks::<2>().0.iter().flat_map(|&[gray, alpha]| [gray, gray, gray, alpha]).collect();
        }
        other => return Err(reject(format!("invalid PNG: the decoder returned {other:?} pixels, not RGBA"))),
    }
    Ok(Rgba8 { width, height, rgba })
}
