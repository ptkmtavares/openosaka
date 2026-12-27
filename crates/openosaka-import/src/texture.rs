//! Pixels -> KTX2. Opaque (24 bpp) textures of the original and the model textures of a mod, with alpha or without,
//! become UASTC LDR 4x4 + Zstd; everything lossless (32 bpp textures of the original, UI, masks) becomes
//! `R8G8B8A8_UNORM` / `R8_UNORM` + Zstd. All linear, top-left origin, full mip chain.
//!
//! Mip chain: our own 2x2 box filter (odd sizes clamp the edge texel), identical for every format. For UASTC each
//! level is encoded on its own (the encoder's mipmap generator is not used), RDO off, default quality.
//! `basis-universal` only emits `.basis`, so the raw 16-byte UASTC blocks are lifted from the slice and wrapped
//! in a KTX2 container written here.

use crate::model::U32_BYTES;
use crate::original::tga::TexturePixels;
use crate::{ImportError, Result};
use basis_universal::{BasisTextureFormat, ColorSpace, Compressor, CompressorParams, encoder_init};
use openosaka_content::texture::BC7_BLOCK_SIDE;
use std::borrow::Cow;

const VK_FORMAT_UNDEFINED: u32 = 0;
const VK_FORMAT_R8_UNORM: u32 = 9;
const VK_FORMAT_R8G8B8A8_UNORM: u32 = 37;
/// Minimum level-0 PSNR ([`uastc_psnr_db`]) for UASTC output; noisy textures below it are stored lossless instead.
pub(crate) const UASTC_MIN_PSNR_DB: f64 = 40.0;
/// [`UASTC_MIN_PSNR_DB`] of a texture with alpha. Lower, because only its visible texels are measured: a drawing's
/// outline weighs more than in an opaque picture. Soft shapes and outlined drawings of 36 dB and above look the same
/// magnified four times, and thin lettering, which falls below, stays lossless.
const UASTC_ALPHA_MIN_PSNR_DB: f64 = 36.0;
const ZSTD_LEVEL: i32 = 12;
/// UASTC pack level 3 ("Slow"). `set_uastc_quality_level` ORs into the constructor's default flags (level 2 = 0b10),
/// so 3 gives effective level 3; 4 would OR to 6 (undefined), hence 3 is the highest usable value.
const UASTC_QUALITY: u32 = 3;
/// Offset of the first level-index entry: the 48-byte header plus the 32-byte DFD, KVD and SGD index (KTX2 spec).
const KTX2_LEVEL_INDEX_OFFSET: usize = 80;
/// Bytes per level-index entry: byte offset, byte length and uncompressed length, three u64 (KTX2 spec).
const KTX2_LEVEL_ENTRY_LEN: usize = 24;
/// Level payloads start on 16-byte boundaries (one UASTC block). Our writer's choice: each level begins at a block boundary.
const LEVEL_ALIGN: usize = 16;
/// KTX2 `supercompressionScheme` value for Zstandard (KTX 2.0 spec enumeration).
const KTX2_SUPERCOMPRESSION_ZSTD: u32 = 2;
/// Bytes per RGBA8 pixel.
const RGBA_BYTES: usize = 4;
/// Size of `basis_file_header` in `basisu_file_headers.h`; the slice descriptor array follows it.
const BASIS_HEADER_LEN: usize = 77;
/// Offset of the `m_tex_format` byte (`basis_tex_format`) in `basis_file_header`.
const BASIS_TEX_FORMAT_OFFSET: usize = 20;
/// `basis_tex_format::cUASTC4x4` in `basisu_file_headers.h`.
const BASIS_TEX_FORMAT_UASTC4X4: u8 = 1;
/// Offset of the `m_slice_desc_file_ofs` u32 in `basis_file_header`: where the slice descriptors start.
const BASIS_SLICE_DESC_OFS_OFFSET: usize = 65;
/// Field offsets inside a `basis_slice_desc` (23 packed bytes, `basisu_file_headers.h`).
const SLICE_NUM_BLOCKS_X_OFFSET: usize = 9;
const SLICE_NUM_BLOCKS_Y_OFFSET: usize = 11;
const SLICE_FILE_OFS_OFFSET: usize = 13;
const SLICE_FILE_SIZE_OFFSET: usize = 17;
/// A UASTC 4x4 block is 128 bits, so a slice of `bx * by` blocks is `bx * by * UASTC_BLOCK_BYTES` bytes.
const UASTC_BLOCK_BYTES: usize = 16;
/// `versionNumber` written in the KHR data format descriptor (KTX2 writes 2).
const KHR_DFD_VERSION: u32 = 2;
/// KHR `colorModel` for RGBSDA (plain sampled RGB channels).
const KHR_COLOR_MODEL_RGBSDA: u32 = 1;
/// KHR `colorModel` for UASTC (value 166 in the KHR data format registry).
const KHR_COLOR_MODEL_UASTC: u32 = 166;
/// KHR `colorPrimaries` for BT.709.
const KHR_PRIMARIES_BT709: u32 = 1;
/// KHR `transferFunction` for linear.
const KHR_TRANSFER_LINEAR: u32 = 1;
/// UASTC 4x4 texel block dimension, stored as dimension minus one in the DFD.
const UASTC_TEXEL_DIM_MINUS_ONE: u32 = 3;
/// UASTC block bit length minus one (128 bits), the sample's `bitLength` field in the DFD.
const UASTC_SAMPLE_BITS_MINUS_ONE: u32 = 127;
/// KHR `channelType` of a UASTC sample without alpha (`KHR_DF_CHANNEL_UASTC_RGB`).
const KHR_CHANNEL_UASTC_RGB: u32 = 0;
/// KHR `channelType` of a UASTC sample with alpha (`KHR_DF_CHANNEL_UASTC_RGBA`).
const KHR_CHANNEL_UASTC_RGBA: u32 = 3;
/// DFD `totalSize` word, in bytes.
const DFD_TOTAL_SIZE_LEN: u32 = 4;
/// Basic descriptor block header of a KHR DFD, in bytes, before the sample records.
const DFD_BLOCK_HEADER_LEN: u32 = 24;
/// One KHR DFD sample record, in bytes.
const DFD_SAMPLE_LEN: u32 = 16;

/// One mip level's raw payload.
struct Level<'a> {
    data: Cow<'a, [u8]>,
}

/// Number of levels in a full chain.
fn level_count(width: u32, height: u32) -> u32 {
    width.max(height).ilog2() + 1
}

/// Next mip of an interleaved `channels`-per-pixel image using a 2x2 box filter (edge clamp, round half up).
fn box_down(src: &[u8], w: u32, h: u32, channels: usize) -> (u32, u32, Vec<u8>) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let (w, h) = (w as usize, h as usize);
    let mut out = Vec::with_capacity(nw as usize * nh as usize * channels);
    for y in 0..nh as usize {
        let (y0, y1) = ((2 * y).min(h - 1), (2 * y + 1).min(h - 1));
        for x in 0..nw as usize {
            let (x0, x1) = ((2 * x).min(w - 1), (2 * x + 1).min(w - 1));
            for c in 0..channels {
                let sum = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)]
                    .iter()
                    .map(|&(px, py)| u32::from(src[(py * w + px) * channels + c]))
                    .sum::<u32>();
                out.push(((sum + 2) / 4) as u8);
            }
        }
    }
    (nw, nh, out)
}

/// Level 0 is borrowed from `base`; only the derived levels are allocated.
fn mip_chain(width: u32, height: u32, base: &[u8], channels: usize, mips: bool) -> Vec<(u32, u32, Cow<'_, [u8]>)> {
    let mut levels = vec![(width, height, Cow::Borrowed(base))];
    let wanted = if mips { level_count(width, height) as usize } else { 1 };
    while levels.len() < wanted {
        let (w, h, last) = levels.last().map(|(w, h, d)| (*w, *h, d.as_ref())).unwrap_or((1, 1, &[]));
        let (nw, nh, next) = box_down(last, w, h, channels);
        levels.push((nw, nh, Cow::Owned(next)));
    }
    levels
}

/// Basic DFD for an 8-bit-per-channel UNORM format: `channels` is a list of KTX2 channel ids in memory order.
fn dfd_unorm8(channel_ids: &[u32]) -> Vec<u8> {
    let block = DFD_BLOCK_HEADER_LEN + DFD_SAMPLE_LEN * channel_ids.len() as u32;
    let mut words = vec![
        DFD_TOTAL_SIZE_LEN + block,
        0,
        KHR_DFD_VERSION | block << 16,
        KHR_COLOR_MODEL_RGBSDA | KHR_PRIMARIES_BT709 << 8 | KHR_TRANSFER_LINEAR << 16, // RGBSDA, BT.709 primaries, linear transfer
        0,                                                                             // 1x1x1x1 texel block
        channel_ids.len() as u32,
        0,
    ];
    for (i, &id) in channel_ids.iter().enumerate() {
        words.push((8 * i as u32) | (7 << 16) | (id << 24));
        words.push(0);
        words.push(0);
        words.push(255);
    }
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// UASTC LDR 4x4 DFD, linear, RGBA with `alpha` and RGB without.
fn dfd_uastc(alpha: bool) -> Vec<u8> {
    let channel = if alpha { KHR_CHANNEL_UASTC_RGBA } else { KHR_CHANNEL_UASTC_RGB };
    [
        DFD_TOTAL_SIZE_LEN + DFD_BLOCK_HEADER_LEN + DFD_SAMPLE_LEN,
        0,
        KHR_DFD_VERSION | (DFD_BLOCK_HEADER_LEN + DFD_SAMPLE_LEN) << 16,
        KHR_COLOR_MODEL_UASTC | KHR_PRIMARIES_BT709 << 8 | KHR_TRANSFER_LINEAR << 16,
        UASTC_TEXEL_DIM_MINUS_ONE | UASTC_TEXEL_DIM_MINUS_ONE << 8,
        UASTC_BLOCK_BYTES as u32,
        0,
        UASTC_SAMPLE_BITS_MINUS_ONE << 16 | channel << 24,
        0,
        0,
        u32::MAX,
    ]
    .iter()
    .flat_map(|w| w.to_le_bytes())
    .collect()
}

/// Wraps level payloads (largest first) in a Zstd-supercompressed KTX2 container.
fn write_ktx2(
    vk_format: u32,
    type_size: u32,
    width: u32,
    height: u32,
    dfd: &[u8],
    levels: &[Level<'_>],
) -> Result<Vec<u8>> {
    let count = levels.len();
    let mut compressed = Vec::with_capacity(count);
    for level in levels {
        compressed.push(
            zstd::bulk::compress(&level.data, ZSTD_LEVEL).map_err(|e| ImportError::Encode(format!("zstd: {e}")))?,
        );
    }
    let dfd_ofs = KTX2_LEVEL_INDEX_OFFSET + KTX2_LEVEL_ENTRY_LEN * count;
    let mut cursor = (dfd_ofs + dfd.len()).next_multiple_of(LEVEL_ALIGN);
    let mut offsets = vec![0usize; count];
    for i in (0..count).rev() {
        offsets[i] = cursor; // smallest mip first in the file
        cursor = (cursor + compressed[i].len()).next_multiple_of(LEVEL_ALIGN);
    }
    let mut out = vec![0u8; cursor];
    let identifier = openosaka_content::texture::KTX2_IDENTIFIER;
    out[..identifier.len()].copy_from_slice(&identifier);
    let header = [
        vk_format,
        type_size,
        width,
        height,
        0,
        0,
        1,
        count as u32,
        KTX2_SUPERCOMPRESSION_ZSTD,
        dfd_ofs as u32,
        dfd.len() as u32,
    ];
    for (i, v) in header.iter().enumerate() {
        let at = identifier.len() + U32_BYTES * i;
        out[at..at + U32_BYTES].copy_from_slice(&v.to_le_bytes());
    }
    // kvd and sgd: offset/length 0 (bytes 56..80 stay zero).
    out[dfd_ofs..dfd_ofs + dfd.len()].copy_from_slice(dfd);
    for i in 0..count {
        let at = KTX2_LEVEL_INDEX_OFFSET + KTX2_LEVEL_ENTRY_LEN * i;
        out[at..at + 8].copy_from_slice(&(offsets[i] as u64).to_le_bytes());
        out[at + 8..at + 16].copy_from_slice(&(compressed[i].len() as u64).to_le_bytes());
        out[at + 16..at + 24].copy_from_slice(&(levels[i].data.len() as u64).to_le_bytes());
        out[offsets[i]..offsets[i] + compressed[i].len()].copy_from_slice(&compressed[i]);
    }
    Ok(out)
}

fn check_size(width: u32, height: u32, len: usize, channels: usize) -> Result<()> {
    if width == 0 || height == 0 {
        return Err(ImportError::Contract(format!("texture has zero size {width}x{height}")));
    }
    let expected = (width as usize).checked_mul(height as usize).and_then(|n| n.checked_mul(channels));
    if expected != Some(len) {
        return Err(ImportError::Contract(format!(
            "{width}x{height} texture needs {channels} bytes/pixel, got {len} bytes"
        )));
    }
    Ok(())
}

fn lossless(vk_format: u32, channel_ids: &[u32], width: u32, height: u32, data: &[u8], mips: bool) -> Result<Vec<u8>> {
    let channels = channel_ids.len();
    check_size(width, height, data.len(), channels)?;
    let levels: Vec<Level<'_>> =
        mip_chain(width, height, data, channels, mips).into_iter().map(|(_, _, data)| Level { data }).collect();
    write_ktx2(vk_format, 1, width, height, &dfd_unorm8(channel_ids), &levels)
}

const RGBA_CHANNELS: [u32; 4] = [0, 1, 2, 15];

/// Lossless `R8G8B8A8_UNORM` KTX2 (Zstd, linear, full mip chain).
pub fn encode_lossless_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    lossless(VK_FORMAT_R8G8B8A8_UNORM, &RGBA_CHANNELS, width, height, rgba, true)
}

/// Lossless `R8_UNORM` KTX2 (Zstd, linear, full mip chain).
pub fn encode_lossless_r8(width: u32, height: u32, values: &[u8]) -> Result<Vec<u8>> {
    lossless(VK_FORMAT_R8_UNORM, &[0], width, height, values, true)
}

/// Lossless `R8G8B8A8_UNORM` KTX2 with a single level (exact pixel use: UI).
pub fn encode_lossless_rgba_no_mips(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    lossless(VK_FORMAT_R8G8B8A8_UNORM, &RGBA_CHANNELS, width, height, rgba, false)
}

/// Lossless `R8_UNORM` KTX2 with a single level (exact pixel use: masks).
pub fn encode_lossless_r8_no_mips(width: u32, height: u32, values: &[u8]) -> Result<Vec<u8>> {
    lossless(VK_FORMAT_R8_UNORM, &[0], width, height, values, false)
}

/// Raw UASTC 4x4 blocks of one image (no mips, RDO off, linear), encoded in at most `threads` bands of whole block rows,
/// each on its own thread. A block is encoded from its own texels alone, so the bands change how long it takes and not a
/// byte of the result.
fn uastc_blocks(rgba: &[u8], width: u32, height: u32, threads: usize) -> Result<Vec<u8>> {
    let band_rows = (height.div_ceil(BC7_BLOCK_SIDE) as usize).div_ceil(threads) * BC7_BLOCK_SIDE as usize;
    let mut bands = rgba.chunks(width as usize * RGBA_BYTES * band_rows);
    let Some(first) = bands.next() else { return Ok(Vec::new()) };
    let encode = |band: &[u8]| uastc_band(band, width, (band.len() / (width as usize * RGBA_BYTES)) as u32);
    std::thread::scope(|scope| {
        let workers: Vec<_> = bands.map(|band| scope.spawn(move || encode(band))).collect();
        let mut blocks = encode(first)?;
        for worker in workers {
            blocks.extend(worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))?);
        }
        Ok(blocks)
    })
}

/// [`uastc_blocks`] of one band. The compressor runs on the calling thread only: the thread pool of `basis-universal` sets
/// its stop flag without its lock, so a pool with a second thread can miss the signal and never finish.
/// Source: `job_pool::~job_pool` in `basisu_enc.cpp`.
fn uastc_band(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
    encoder_init();
    let mut params = CompressorParams::new();
    params.set_basis_format(BasisTextureFormat::UASTC4x4);
    params.set_color_space(ColorSpace::Linear);
    params.set_generate_mipmaps(false);
    params.set_uastc_quality_level(UASTC_QUALITY);
    params.source_image_mut(0).init(rgba, width, height, 4);
    let mut compressor = Compressor::new(1);
    // SAFETY: parameters come from the safe builder with a fully initialised source image.
    unsafe {
        if !compressor.init(&params) {
            return Err(ImportError::Encode("UASTC compressor rejected parameters".into()));
        }
        compressor.process().map_err(|e| ImportError::Encode(format!("UASTC encode failed: {e:?}")))?;
    }
    let basis = compressor.basis_file();
    let u16_at = |at: usize| basis.get(at..at + 2).map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])));
    let u32_at = |at: usize| basis.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let bad = || ImportError::Format("malformed .basis from encoder".into());
    if basis.len() < BASIS_HEADER_LEN
        || &basis[..2] != b"sB"
        || basis[BASIS_TEX_FORMAT_OFFSET] != BASIS_TEX_FORMAT_UASTC4X4
    {
        return Err(bad());
    }
    let slice_descs = u32_at(BASIS_SLICE_DESC_OFS_OFFSET).ok_or_else(bad)?;
    let (bx, by) = (
        u16_at(slice_descs + SLICE_NUM_BLOCKS_X_OFFSET).ok_or_else(bad)?,
        u16_at(slice_descs + SLICE_NUM_BLOCKS_Y_OFFSET).ok_or_else(bad)?,
    );
    let (ofs, size) = (
        u32_at(slice_descs + SLICE_FILE_OFS_OFFSET).ok_or_else(bad)?,
        u32_at(slice_descs + SLICE_FILE_SIZE_OFFSET).ok_or_else(bad)?,
    );
    if size != bx * by * UASTC_BLOCK_BYTES {
        return Err(bad());
    }
    basis.get(ofs..ofs + size).map(<[u8]>::to_vec).ok_or_else(bad)
}

/// KTX2 for a decoded TGA: lossless RGBA when `has_alpha` (32 bpp source), UASTC LDR otherwise
/// (falling back to lossless RGBA when UASTC is below `UASTC_MIN_PSNR_DB`).
pub fn encode_texture(pixels: &TexturePixels, has_alpha: bool) -> Result<Vec<u8>> {
    if has_alpha {
        return encode_lossless_rgba(pixels.width, pixels.height, &pixels.rgba);
    }
    // The importer encodes one texture per thread.
    encode_compressed(pixels, 1)
}

/// UASTC LDR with or without alpha, or lossless RGBA when UASTC is below its minimum PSNR. A texture with alpha whose sides
/// are not whole blocks is lossless too: the renderer could not upload it compressed, so UASTC would only cost quality.
pub(crate) fn encode_compressed(pixels: &TexturePixels, threads: usize) -> Result<Vec<u8>> {
    let (w, h) = (pixels.width, pixels.height);
    let alpha = pixels.rgba.as_chunks::<RGBA_BYTES>().0.iter().any(|texel| texel[3] != u8::MAX);
    if alpha && !(w.is_multiple_of(BC7_BLOCK_SIDE) && h.is_multiple_of(BC7_BLOCK_SIDE)) {
        return encode_lossless_rgba(w, h, &pixels.rgba);
    }
    let floor = if alpha { UASTC_ALPHA_MIN_PSNR_DB } else { UASTC_MIN_PSNR_DB };
    check_size(w, h, pixels.rgba.len(), RGBA_BYTES)?;
    let mut levels = vec![Level { data: Cow::Owned(uastc_blocks(&pixels.rgba, w, h, threads)?) }];
    let dfd = dfd_uastc(alpha);
    let first_level = write_ktx2(VK_FORMAT_UNDEFINED, 1, w, h, &dfd, &levels)?;
    if uastc_psnr_db(&first_level, &pixels.rgba)? < floor {
        return encode_lossless_rgba(w, h, &pixels.rgba);
    }
    for (lw, lh, data) in mip_chain(w, h, &pixels.rgba, RGBA_BYTES, true).into_iter().skip(1) {
        levels.push(Level { data: Cow::Owned(uastc_blocks(&data, lw, lh, threads)?) });
    }
    if levels.len() == 1 { Ok(first_level) } else { write_ktx2(VK_FORMAT_UNDEFINED, 1, w, h, &dfd, &levels) }
}

/// PSNR of the transcoded level 0 against the source, as drawn: each texel is blended over black and over white, and the
/// larger difference of each channel counts. The colour of a transparent texel does not show, so it is no error, and a
/// texel transparent in both is left out: empty space around a drawing would hide what happened to its edges. An opaque
/// image is measured on its RGB.
fn uastc_psnr_db(ktx: &[u8], rgba: &[u8]) -> Result<f64> {
    let transcoder = basisu::Transcoder::new(ktx).map_err(|e| ImportError::Encode(format!("basisu open: {e:?}")))?;
    let decoded = transcoder
        .transcode(0, basisu::TargetFormat::Rgba32, basisu::DecodeFlags::NONE)
        .map_err(|e| ImportError::Encode(format!("basisu transcode: {e:?}")))?;
    if decoded.len() != rgba.len() {
        return Err(ImportError::Contract("transcoded size differs from source".into()));
    }
    let white = f64::from(u8::MAX);
    let (mut squared, mut visible) = (0f64, 0usize);
    for (a, b) in rgba.as_chunks::<RGBA_BYTES>().0.iter().zip(decoded.as_chunks::<RGBA_BYTES>().0) {
        let [alpha_a, alpha_b] = [a[3], b[3]].map(|alpha| f64::from(alpha) / white);
        if alpha_a == 0.0 && alpha_b == 0.0 {
            continue;
        }
        visible += 1;
        for c in 0..3 {
            let over_black = f64::from(a[c]) * alpha_a - f64::from(b[c]) * alpha_b;
            let over_white = over_black - white * (alpha_a - alpha_b);
            squared += over_black.abs().max(over_white.abs()).powi(2);
        }
    }
    let mse = squared / (visible.max(1) * 3) as f64;
    Ok(if mse == 0.0 { f64::INFINITY } else { 10.0 * (255.0f64 * 255.0 / mse).log10() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_encoder_writes_the_same_file_on_any_number_of_threads() {
        // The last row of blocks is cut, and with it the last band.
        let (width, height) = (96u32, 62u32);
        let rgba = (0..width * height)
            .flat_map(|at| {
                let (x, y) = (at % width, at / width);
                [(x * 2) as u8, (y * 3) as u8, (x + y) as u8, u8::MAX]
            })
            .collect();
        let pixels = TexturePixels { width, height, rgba };
        let alone = encode_compressed(&pixels, 1).unwrap();
        assert_eq!(alone[12..16], VK_FORMAT_UNDEFINED.to_le_bytes(), "compressed, or the case proves nothing");
        for threads in [2, 7, 64] {
            assert!(encode_compressed(&pixels, threads).unwrap() == alone, "{threads} threads");
        }
    }

    #[test]
    fn oversized_dimensions_are_rejected_without_overflow() {
        assert!(encode_lossless_rgba(u32::MAX, u32::MAX, &[]).is_err());
    }
}
