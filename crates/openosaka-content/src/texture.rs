use std::path::PathBuf;

use crate::{ContentError, Result};

/// Twelve-byte file signature from the Khronos KTX 2.0 specification.
pub const KTX2_IDENTIFIER: [u8; 12] = *b"\xabKTX 20\xbb\r\n\x1a\n";

/// How much of a texture's mip chain a decode keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextureLevels {
    /// Every level of the file (`mipmaps=on`).
    #[default]
    Chain,
    /// Level 0 only: the original's one-level footprint (`mipmaps=off`, the default), roughly a quarter less decode
    /// work and memory than a full mip chain.
    Base,
}

impl TextureLevels {
    /// The levels a renderer with `mipmaps` on or off samples.
    pub const fn for_mipmaps(mipmaps: bool) -> Self {
        if mipmaps { Self::Chain } else { Self::Base }
    }

    fn count(self, available: usize) -> usize {
        match self {
            Self::Chain => available,
            Self::Base => 1,
        }
    }
}

/// Decoded RGBA8 linear top-left texture with the mip levels its decode kept (`mips[0]` is the base level).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedTexture {
    /// Width of the base level in texels.
    pub width: u32,
    /// Height of the base level in texels.
    pub height: u32,
    /// Mip levels as RGBA8 bytes, base level first.
    pub mips: Vec<Vec<u8>>,
}

impl DecodedTexture {
    /// The base level's RGBA8 bytes.
    pub fn base_rgba(&self) -> &[u8] {
        self.mips.first().map_or(&[], Vec::as_slice)
    }
}

/// Side of a BC7 block in texels (a block is a 4x4 tile, like UASTC's).
pub const BC7_BLOCK_SIDE: u32 = 4;
/// Bytes of a BC7 block, and of the UASTC block it is made from (both are 128 bits).
const BC7_BLOCK_BYTES: u64 = 16;

/// A texture transcoded from UASTC to BC7 blocks, linear top-left, with the mip levels its transcode kept (`mips[0]` is
/// the base level). A level of `w` x `h` texels is `ceil(w / 4)` x `ceil(h / 4)` blocks of 16 bytes, row after row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bc7Texture {
    /// Width of the base level in texels (a multiple of 4).
    pub width: u32,
    /// Height of the base level in texels (a multiple of 4).
    pub height: u32,
    /// Mip levels as BC7 blocks, base level first.
    pub mips: Vec<Vec<u8>>,
}

/// Where the container bytes of a [`TextureImage`] are.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    /// Held by the image.
    Memory(Vec<u8>),
    /// A file that holds them, read again by every decode ([`TextureImage::stored_at`]).
    File(PathBuf),
}

/// A loaded 2D KTX2 texture image: width, height, and whether any texel has an alpha below 255 are known up front, while
/// pixel decoding happens on demand ([`decode`](Self::decode)) and is owned by the renderer; a simulation or headless pass
/// never decodes. The container is held in memory or, once [`stored_at`](Self::stored_at) says where its file is, left on
/// disk: a renderer that decodes the texture once per GPU context then reads the file each time instead of the scene
/// keeping every encoded texture for its whole life.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureImage {
    /// Width of the base level in texels.
    pub width: u32,
    /// Height of the base level in texels.
    pub height: u32,
    /// The source image carries at least one texel with alpha < 255 (D3D alpha format of `00468340`).
    pub alpha: bool,
    /// The container holds UASTC blocks (not raw RGBA8).
    uastc: bool,
    /// Size of the container in bytes, held or not.
    encoded_len: u64,
    source: Source,
}

impl TextureImage {
    /// Parses the KTX2 header and data-format descriptor of `bytes` and scans level 0 for alpha texels only when the
    /// format allows them (UASTC RGB files are provably opaque without decoding).
    pub fn from_ktx2(bytes: Vec<u8>) -> Result<Self> {
        let (reader, header, (width, height)) = open_ktx2(&bytes)?;
        let uastc = matches!((header.format, reader.color_model()), (None, Some(ktx2::ColorModel::UASTC)));
        let alpha = match (header.format, reader.color_model()) {
            (Some(ktx2::Format::R8G8B8A8_UNORM), _) => rgba_has_alpha(&bytes)?,
            (None, Some(ktx2::ColorModel::UASTC)) => {
                let rgb_only = reader.dfd_blocks().iter().any(|b| match b {
                    ktx2::dfd::Block::Basic(basic) => {
                        basic.color_model == Some(ktx2::ColorModel::UASTC)
                            && basic.sample_information.len() == 1
                            && basic.sample_information[0].channel_type == 0
                    }
                    _ => false,
                });
                if rgb_only { false } else { uastc_has_alpha(&bytes)? }
            }
            (fmt, model) => {
                return Err(ContentError::Format(format!("unsupported ktx2 format {fmt:?} (color model {model:?})")));
            }
        };
        Ok(Self { width, height, alpha, uastc, encoded_len: bytes.len() as u64, source: Source::Memory(bytes) })
    }

    /// Forgets the in-memory container: from now on [`decode`](Self::decode) reads `path`, which must hold the same bytes
    /// (the file this image was read from). Reading it again can fail where holding the bytes could not: the file may have
    /// gone away.
    #[must_use]
    pub fn stored_at(mut self, path: PathBuf) -> Self {
        self.source = Source::File(path);
        self
    }

    /// Decodes the levels `levels` asks for.
    pub fn decode(&self, levels: TextureLevels) -> Result<DecodedTexture> {
        match &self.source {
            Source::Memory(bytes) => decode_ktx2_rgba_levels(bytes, levels),
            Source::File(path) => decode_ktx2_rgba_levels(&std::fs::read(path)?, levels),
        }
    }

    /// Whether [`transcode_bc7`](Self::transcode_bc7) can serve this image: its container holds UASTC blocks, which
    /// transcode to BC7 almost without loss (an RGBA8 container is lossless and stays so), and its sides are whole numbers
    /// of blocks, which a BC7 texture must be.
    pub fn can_transcode_bc7(&self) -> bool {
        self.uastc && self.width.is_multiple_of(BC7_BLOCK_SIDE) && self.height.is_multiple_of(BC7_BLOCK_SIDE)
    }

    /// Transcodes the levels `levels` asks for to BC7, without decoding them to RGBA8. Fails for an image
    /// [`can_transcode_bc7`](Self::can_transcode_bc7) refuses.
    pub fn transcode_bc7(&self, levels: TextureLevels) -> Result<Bc7Texture> {
        if !self.can_transcode_bc7() {
            return Err(ContentError::Format(format!(
                "a {}x{} texture{} cannot be transcoded to BC7",
                self.width,
                self.height,
                if self.uastc { "" } else { " that is not UASTC" }
            )));
        }
        match &self.source {
            Source::Memory(bytes) => transcode_ktx2_bc7(bytes, levels),
            Source::File(path) => transcode_ktx2_bc7(&std::fs::read(path)?, levels),
        }
    }

    /// Size of the KTX2 container in bytes, whether the image holds it or not.
    pub fn encoded_len(&self) -> u64 {
        self.encoded_len
    }

    /// Bytes of the container the image holds in memory: all of them until [`stored_at`](Self::stored_at), none after.
    pub fn held_len(&self) -> u64 {
        match &self.source {
            Source::Memory(_) => self.encoded_len,
            Source::File(_) => 0,
        }
    }
}

/// Largest accepted texture side (the original's textures are at most 1024; wgpu's common 2D limit is 16384).
pub const MAX_DIMENSION: u32 = 16384;
/// Largest accepted KTX2 level count (also bounded by the count the dimensions allow).
pub const MAX_LEVELS: usize = 32;
/// Largest accepted total of decoded bytes (supercompressed levels and RGBA output) per texture.
pub const MAX_DECODED_BYTES: u64 = 512 * 1024 * 1024;

/// The size of a KTX2 texture's base level and the name of its texel format (`UASTC`, `RGBA8` or `R8`), read from its
/// header without decoding a texel.
///
/// # Errors
///
/// The bytes are not a 2D KTX2 texture in one of those formats.
pub fn ktx2_summary(bytes: &[u8]) -> Result<(u32, u32, &'static str)> {
    let (reader, header, (width, height)) = open_ktx2(bytes)?;
    let format = match (header.format, reader.color_model()) {
        (Some(ktx2::Format::R8G8B8A8_UNORM), _) => "RGBA8",
        (Some(ktx2::Format::R8_UNORM), _) => "R8",
        (None, Some(ktx2::ColorModel::UASTC)) => "UASTC",
        (format, model) => {
            return Err(ContentError::Format(format!("unsupported ktx2 format {format:?} (color model {model:?})")));
        }
    };
    Ok((width, height, format))
}

type OpenedKtx2<'a> = (ktx2::Reader<&'a [u8]>, ktx2::Header, (u32, u32));

fn open_ktx2(bytes: &[u8]) -> Result<OpenedKtx2<'_>> {
    let reader = ktx2::Reader::new(bytes).map_err(|e| ContentError::Format(format!("ktx2 parse: {e}")))?;
    let header = reader.header();
    let size = validate_2d_header(&header)?;
    validate_level_count(reader.levels().len(), size.0, size.1)?;
    Ok((reader, header, size))
}

/// Whether a texel of `rgba` has an alpha below 255.
fn any_alpha(rgba: &[u8]) -> bool {
    rgba.as_chunks::<4>().0.iter().any(|texel| texel[3] != u8::MAX)
}

fn rgba_has_alpha(bytes: &[u8]) -> Result<bool> {
    Ok(any_alpha(decode_ktx2_rgba_levels(bytes, TextureLevels::Base)?.base_rgba()))
}

/// Whether level 0 of a UASTC file has a texel with alpha below 255. Goes one row of blocks at a time and stops at the
/// first such texel: a drawing on empty space, the usual texture with alpha, has one in its first rows.
fn uastc_has_alpha(bytes: &[u8]) -> Result<bool> {
    let (reader, header, (width, height)) = open_ktx2(bytes)?;
    let level = reader.levels().next().ok_or_else(|| ContentError::Format("ktx2 has no level 0".into()))?;
    let (bx, by) = (width.div_ceil(BC7_BLOCK_SIDE), height.div_ceil(BC7_BLOCK_SIDE));
    let row_bytes = u64::from(bx) * BC7_BLOCK_BYTES;
    let expected = row_bytes * u64::from(by);
    charge(&mut 0, expected)?;
    let raw = decompress_level(header.supercompression_scheme, level, expected)?;
    let mut rgba = vec![0u8; (width * BC7_BLOCK_SIDE * 4) as usize];
    for (row, blocks) in (0u32..).zip(raw.chunks_exact(row_bytes as usize)) {
        let rows = (height - row * BC7_BLOCK_SIDE).min(BC7_BLOCK_SIDE);
        let texels = &mut rgba[..(width * rows * 4) as usize];
        transcode_blocks(blocks, (bx, 1), (width, rows), basisu::TargetFormat::Rgba32, texels)
            .ok_or_else(|| ContentError::Format(format!("ktx2 UASTC transcode failed at block row {row}")))?;
        if any_alpha(texels) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Transcodes the `bx` by `by` UASTC blocks in `raw`, which cover `width` by `height` texels, to `target` in `out`; `None` when they are not valid.
fn transcode_blocks(
    raw: &[u8],
    (bx, by): (u32, u32),
    (width, height): (u32, u32),
    target: basisu::TargetFormat,
    out: &mut [u8],
) -> Option<()> {
    let flags = basisu::DecodeFlags::NONE.bits();
    basisu::dispatch::transcode_uastc(raw, false, bx, by, width, height, target.as_i32(), flags, out).map(drop)
}

fn validate_2d_header(header: &ktx2::Header) -> Result<(u32, u32)> {
    let (w, h) = (header.pixel_width, header.pixel_height);
    if w == 0 || h == 0 {
        return Err(ContentError::Format(format!("ktx2 has zero dimensions {w}x{h}")));
    }
    if w > MAX_DIMENSION || h > MAX_DIMENSION {
        return Err(ContentError::Format(format!("ktx2 dimensions {w}x{h} exceed {MAX_DIMENSION}")));
    }
    if header.face_count != 1 || header.layer_count > 1 || header.pixel_depth > 1 {
        return Err(ContentError::Format(format!(
            "ktx2 is not a 2D single-layer texture (depth={}, layers={}, faces={})",
            header.pixel_depth, header.layer_count, header.face_count
        )));
    }
    Ok((w, h))
}

/// Levels a `w`x`h` chain can have (down to 1x1).
fn levels_allowed(w: u32, h: u32) -> usize {
    (u32::BITS - w.max(h).leading_zeros()) as usize
}

/// Level count checked against [`MAX_LEVELS`] and the dimensions, before any level is read.
fn validate_level_count(count: usize, w: u32, h: u32) -> Result<()> {
    if count == 0 {
        return Err(ContentError::Format("ktx2 has no mip levels".into()));
    }
    let allowed = levels_allowed(w, h).min(MAX_LEVELS);
    if count > allowed {
        return Err(ContentError::Format(format!(
            "ktx2 has {count} levels, a {w}x{h} texture allows at most {allowed}"
        )));
    }
    Ok(())
}

/// Side of mip `level` (callers bound `level` by [`validate_level_count`], so the shift never overflows).
fn level_side(side: u32, level: usize) -> u32 {
    u32::try_from(level).ok().and_then(|level| side.checked_shr(level)).unwrap_or(0).max(1)
}

/// Adds `bytes` to the per-texture decode budget, refusing past [`MAX_DECODED_BYTES`].
fn charge(budget: &mut u64, bytes: u64) -> Result<()> {
    *budget = budget.saturating_add(bytes);
    if *budget > MAX_DECODED_BYTES {
        return Err(ContentError::Format(format!("ktx2 decodes to more than {MAX_DECODED_BYTES} bytes")));
    }
    Ok(())
}

/// Level bytes after supercompression. `expected` is derived from the header dimensions and format; the file's
/// `uncompressed_byte_length` must equal it, and only then is anything decompressed or copied.
fn decompress_level(
    scheme: Option<ktx2::SupercompressionScheme>,
    level: ktx2::Level<'_>,
    expected: u64,
) -> Result<Vec<u8>> {
    if level.uncompressed_byte_length != expected {
        return Err(ContentError::Format(format!(
            "ktx2 level uncompressed length {} does not match the {expected} bytes its dimensions require",
            level.uncompressed_byte_length
        )));
    }
    let want = usize::try_from(expected)
        .map_err(|_| ContentError::Format("ktx2 level uncompressed length overflow".into()))?;
    match scheme {
        Some(ktx2::SupercompressionScheme::Zstandard) => {
            let raw = zstd::bulk::decompress(level.data, want)
                .map_err(|e| ContentError::Format(format!("ktx2 zstd decompress: {e}")))?;
            if raw.len() != want {
                return Err(ContentError::Format(format!(
                    "ktx2 zstd uncompressed length mismatch: got {}, expected {want}",
                    raw.len()
                )));
            }
            Ok(raw)
        }
        None => {
            if level.data.len() != want {
                return Err(ContentError::Format(format!(
                    "ktx2 uncompressed level length mismatch: got {}, expected {want}",
                    level.data.len()
                )));
            }
            Ok(level.data.to_vec())
        }
        Some(other) => Err(ContentError::Format(format!("unsupported ktx2 supercompression scheme {other:?}"))),
    }
}

/// Decodes a KTX2 texture to RGBA8 with its full mip chain.
pub fn decode_ktx2_rgba(bytes: &[u8]) -> Result<DecodedTexture> {
    decode_ktx2_rgba_levels(bytes, TextureLevels::Chain)
}

/// Decodes a KTX2 texture to RGBA8, transcoding only the levels `levels` keeps: the levels a texture does not use are
/// never decompressed or transcoded.
pub fn decode_ktx2_rgba_levels(bytes: &[u8], levels: TextureLevels) -> Result<DecodedTexture> {
    let (reader, header, (width, height)) = open_ktx2(bytes)?;
    let available = reader.levels();
    let kept = levels.count(available.len());
    let levels = available.take(kept);
    let mut mips = Vec::with_capacity(kept);
    let mut budget = 0u64;
    match (header.format, reader.color_model()) {
        (Some(ktx2::Format::R8G8B8A8_UNORM), _) => {
            for (i, level) in levels.enumerate() {
                let (lw, lh) = (level_side(width, i), level_side(height, i));
                let expected = u64::from(lw) * u64::from(lh) * 4;
                charge(&mut budget, expected)?;
                mips.push(decompress_level(header.supercompression_scheme, level, expected)?);
            }
        }
        (None, Some(ktx2::ColorModel::UASTC)) => {
            for (i, level) in levels.enumerate() {
                let (lw, lh) = (level_side(width, i), level_side(height, i));
                let (bx, by) = (lw.div_ceil(BC7_BLOCK_SIDE), lh.div_ceil(BC7_BLOCK_SIDE));
                let expected_blocks = u64::from(bx) * u64::from(by) * BC7_BLOCK_BYTES;
                let rgba_bytes = u64::from(lw) * u64::from(lh) * 4;
                charge(&mut budget, expected_blocks + rgba_bytes)?;
                let raw = decompress_level(header.supercompression_scheme, level, expected_blocks)?;
                let mut rgba = vec![0u8; (lw as usize) * (lh as usize) * 4];
                transcode_blocks(&raw, (bx, by), (lw, lh), basisu::TargetFormat::Rgba32, &mut rgba)
                    .ok_or_else(|| ContentError::Format(format!("ktx2 UASTC transcode failed at mip {i}")))?;
                mips.push(rgba);
            }
        }
        (fmt, model) => {
            return Err(ContentError::Format(format!("unsupported ktx2 format {fmt:?} (color model {model:?})")));
        }
    }
    Ok(DecodedTexture { width, height, mips })
}

/// Transcodes a UASTC KTX2 texture straight to BC7 blocks, the levels `levels` keeps only. A UASTC block is a BC7 block
/// waiting to be rewritten, so nothing is decoded to pixels. The sides must be multiples of the block side (a BC7
/// texture is a whole number of blocks); a level smaller than a block (the 2x2 and 1x1 ends of a chain) is one block.
fn transcode_ktx2_bc7(bytes: &[u8], levels: TextureLevels) -> Result<Bc7Texture> {
    let (reader, header, (width, height)) = open_ktx2(bytes)?;
    if !width.is_multiple_of(BC7_BLOCK_SIDE) || !height.is_multiple_of(BC7_BLOCK_SIDE) {
        return Err(ContentError::Format(format!("a {width}x{height} texture is not a whole number of BC7 blocks")));
    }
    if (header.format, reader.color_model()) != (None, Some(ktx2::ColorModel::UASTC)) {
        return Err(ContentError::Format(format!(
            "ktx2 format {:?} (color model {:?}) is not UASTC",
            header.format,
            reader.color_model()
        )));
    }
    let available = reader.levels();
    let kept = levels.count(available.len());
    let mut mips = Vec::with_capacity(kept);
    let mut budget = 0u64;
    for (i, level) in available.take(kept).enumerate() {
        let (lw, lh) = (level_side(width, i), level_side(height, i));
        let (bx, by) = (lw.div_ceil(BC7_BLOCK_SIDE), lh.div_ceil(BC7_BLOCK_SIDE));
        let block_bytes = u64::from(bx) * u64::from(by) * BC7_BLOCK_BYTES;
        // The compressed level and the blocks made of it (the same size, UASTC and BC7 blocks are both 16 bytes).
        charge(&mut budget, 2 * block_bytes)?;
        let raw = decompress_level(header.supercompression_scheme, level, block_bytes)?;
        let mut blocks = vec![0u8; raw.len()];
        transcode_blocks(&raw, (bx, by), (lw, lh), basisu::TargetFormat::Bc7Rgba, &mut blocks)
            .ok_or_else(|| ContentError::Format(format!("ktx2 UASTC to BC7 transcode failed at mip {i}")))?;
        mips.push(blocks);
    }
    Ok(Bc7Texture { width, height, mips })
}

/// Level 0 of an `R8_UNORM` KTX2. With `expected_size`, the header must be `expected_size` squared before anything is
/// decoded.
pub fn decode_ktx2_r8_level0(bytes: &[u8], expected_size: Option<u32>) -> Result<(u32, u32, Vec<u8>)> {
    let (reader, header, (width, height)) = open_ktx2(bytes)?;
    if let Some(size) = expected_size
        && (width != size || height != size)
    {
        return Err(ContentError::Contract(format!(
            "clip mask dimensions {width}x{height} do not match requested {size}x{size}"
        )));
    }
    if header.format != Some(ktx2::Format::R8_UNORM) {
        return Err(ContentError::Format(format!("expected R8_UNORM ktx2, got {:?}", header.format)));
    }
    let level = reader.levels().next().ok_or_else(|| ContentError::Format("ktx2 has no level 0".into()))?;
    let expected = u64::from(width) * u64::from(height);
    if expected > MAX_DECODED_BYTES {
        return Err(ContentError::Format(format!("ktx2 decodes to more than {MAX_DECODED_BYTES} bytes")));
    }
    let raw = decompress_level(header.supercompression_scheme, level, expected)?;
    Ok((width, height, raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    const R8: u32 = 9;
    const RGBA8: u32 = 37;
    const ZSTD: u32 = 2;

    /// A minimal KTX2: header, `level_count` index entries each pointing at `data` with `uncompressed` length, an
    /// empty DFD section.
    fn ktx2(format: u32, (w, h): (u32, u32), level_count: u32, scheme: u32, data: &[u8], uncompressed: u64) -> Vec<u8> {
        let levels = vec![(data, uncompressed); level_count.max(1) as usize];
        build_ktx2(format, (w, h), level_count, scheme, &levels)
    }

    /// An uncompressed RGBA8 KTX2 whose level `i` holds `levels[i].0` and declares `levels[i].1` uncompressed bytes.
    fn ktx2_chain((w, h): (u32, u32), levels: &[(&[u8], u64)]) -> Vec<u8> {
        build_ktx2(RGBA8, (w, h), levels.len() as u32, 0, levels)
    }

    fn build_ktx2(format: u32, (w, h): (u32, u32), level_count: u32, scheme: u32, levels: &[(&[u8], u64)]) -> Vec<u8> {
        let dfd_offset = 80 + levels.len() * 24;
        let mut out = KTX2_IDENTIFIER.to_vec();
        for word in [format, 1, w, h, 0, 0, 1, level_count, scheme, dfd_offset as u32, 4, 0, 0] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out.extend_from_slice(&[0; 16]);
        let mut offset = (dfd_offset + 4) as u64;
        for (data, declared) in levels {
            for word in [offset, data.len() as u64, *declared] {
                out.extend_from_slice(&word.to_le_bytes());
            }
            offset += data.len() as u64;
        }
        out.extend_from_slice(&4u32.to_le_bytes());
        for (data, _) in levels {
            out.extend_from_slice(data);
        }
        out
    }

    #[test]
    fn base_levels_decode_level_zero_and_never_read_the_rest() {
        let level0: Vec<u8> = (1..=16).collect();
        let level1 = [20u8, 21, 22, 23];
        let sound = ktx2_chain((2, 2), &[(&level0, 16), (&level1, 4)]);
        let chain = decode_ktx2_rgba(&sound).unwrap();
        assert_eq!(chain.mips, [level0.clone(), level1.to_vec()]);
        let base = decode_ktx2_rgba_levels(&sound, TextureLevels::Base).unwrap();
        assert_eq!((base.width, base.height, base.mips.as_slice()), (2, 2, [level0.clone()].as_slice()));

        // Level 1 declares the wrong size: the whole chain is refused, level 0 alone still decodes.
        let broken = ktx2_chain((2, 2), &[(&level0, 16), (&level1, 1 << 20)]);
        assert!(decode_ktx2_rgba(&broken).is_err());
        assert_eq!(decode_ktx2_rgba_levels(&broken, TextureLevels::Base).unwrap().mips, [level0]);

        assert_eq!(TextureLevels::for_mipmaps(true), TextureLevels::Chain);
        assert_eq!(TextureLevels::for_mipmaps(false), TextureLevels::Base);
    }

    #[test]
    fn a_valid_small_texture_decodes() {
        let pixels = [7u8; 2 * 2 * 4];
        let texture = decode_ktx2_rgba(&ktx2(RGBA8, (2, 2), 1, 0, &pixels, 16)).unwrap();
        assert_eq!((texture.width, texture.height, texture.base_rgba()), (2, 2, &pixels[..]));
        let mask = decode_ktx2_r8_level0(&ktx2(R8, (2, 2), 1, 0, &[1, 0, 0, 1], 4), Some(2)).unwrap();
        assert_eq!(mask.2, [1, 0, 0, 1]);
    }

    #[test]
    fn huge_dimensions_are_refused_before_decoding() {
        for dims in [(100_000, 4), (4, u32::MAX), (16384, 16384)] {
            let error = decode_ktx2_rgba(&ktx2(RGBA8, dims, 1, ZSTD, &[0; 8], 1 << 40)).unwrap_err();
            assert!(matches!(error, ContentError::Format(_)), "{dims:?}: {error}");
        }
        // 16384 squared RGBA is within the side cap but over the 512 MiB decode budget.
        let error = decode_ktx2_rgba(&ktx2(RGBA8, (16384, 16384), 1, ZSTD, &[0; 8], 16384 * 16384 * 4)).unwrap_err();
        assert!(error.to_string().contains("more than"), "{error}");
    }

    #[test]
    fn a_huge_uncompressed_length_is_refused_before_decompressing() {
        for scheme in [0, ZSTD] {
            let error = decode_ktx2_rgba(&ktx2(RGBA8, (4, 4), 1, scheme, &[0; 8], 1 << 40)).unwrap_err();
            assert!(error.to_string().contains("does not match"), "{error}");
            let error = decode_ktx2_r8_level0(&ktx2(R8, (4, 4), 1, scheme, &[0; 8], u64::MAX), None).unwrap_err();
            assert!(error.to_string().contains("does not match"), "{error}");
        }
    }

    #[test]
    fn too_many_levels_are_refused() {
        let error = decode_ktx2_rgba(&ktx2(RGBA8, (4, 4), 40, 0, &[0; 64], 64)).unwrap_err();
        assert!(error.to_string().contains("40 levels"), "{error}");
        // 4x4 allows 3 levels (4, 2, 1).
        let error = decode_ktx2_rgba(&ktx2(RGBA8, (4, 4), 4, 0, &[0; 64], 64)).unwrap_err();
        assert!(error.to_string().contains("at most 3"), "{error}");
        assert_eq!(level_side(4, 40), 1, "no shift overflow");
    }

    #[test]
    fn clip_mask_size_is_checked_before_decoding() {
        let error =
            decode_ktx2_r8_level0(&ktx2(R8, (8000, 8000), 1, ZSTD, &[0; 8], 64_000_000), Some(640)).unwrap_err();
        assert!(matches!(error, ContentError::Contract(_)), "{error}");
    }

    #[test]
    fn an_image_stored_at_its_file_holds_no_bytes_and_decodes_from_the_file() {
        let level0: Vec<u8> = (1..=16).collect();
        let bytes = ktx2_chain((2, 2), &[(&level0, 16)]);
        let held = TextureImage::from_ktx2(bytes.clone()).unwrap();
        assert_eq!((held.encoded_len(), held.held_len()), (bytes.len() as u64, bytes.len() as u64));

        let scratch = openosaka_testkit::Scratch::new("texture-stored-at");
        let path = scratch.join("t.ktx2");
        std::fs::write(&path, &bytes).unwrap();
        let stored = held.clone().stored_at(path.clone());
        assert_eq!((stored.encoded_len(), stored.held_len()), (bytes.len() as u64, 0));
        assert_eq!((stored.width, stored.height, stored.alpha), (held.width, held.height, held.alpha));
        for levels in [TextureLevels::Base, TextureLevels::Chain] {
            assert_eq!(stored.decode(levels).unwrap(), held.decode(levels).unwrap());
        }

        std::fs::remove_file(&path).unwrap();
        assert!(
            matches!(stored.decode(TextureLevels::Base), Err(ContentError::Io(_))),
            "a file that went away is an I/O error"
        );
    }

    #[test]
    fn only_a_uastc_texture_of_whole_blocks_transcodes_to_bc7() {
        // A lossless RGBA8 container stays RGBA8, whatever its size.
        let rgba = ktx2_chain((4, 4), &[(&[0; 64], 64)]);
        let image = TextureImage::from_ktx2(rgba.clone()).unwrap();
        assert!(!image.can_transcode_bc7());
        assert!(matches!(image.transcode_bc7(TextureLevels::Base), Err(ContentError::Format(_))));
        let error = transcode_ktx2_bc7(&rgba, TextureLevels::Base).unwrap_err();
        assert!(error.to_string().contains("not UASTC"), "{error}");
        // A side that is not a whole number of blocks cannot be a BC7 texture.
        let odd = ktx2_chain((6, 4), &[(&[0; 96], 96)]);
        let error = transcode_ktx2_bc7(&odd, TextureLevels::Base).unwrap_err();
        assert!(error.to_string().contains("whole number of BC7 blocks"), "{error}");
    }
}
