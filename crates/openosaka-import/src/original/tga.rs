//! Selected true-color TGA data decoded to canonical top-left RGBA8.
//! Pixel normalization was checked independently against the original's decoder.

use super::{ErrorKind, FormatError, Reader};

// CONFIRMED corpus ceiling: all 252 source images are at most 512×512 pixels.
// This decoder intentionally supports that corpus, not arbitrary-sized TGA.
const MAX_RGBA_BYTES: usize = 512 * 512 * 4;

/// Descriptor attribute-bit count mask. Source: TGA image descriptor layout.
const DESCRIPTOR_ALPHA_BITS: u8 = 0x0f;
/// Descriptor right-to-left origin flag. Source: TGA image descriptor layout.
const DESCRIPTOR_RIGHT_ORIGIN: u8 = 0x10;
/// Descriptor top-to-bottom origin flag. Source: TGA image descriptor layout.
const DESCRIPTOR_TOP_ORIGIN: u8 = 0x20;
/// Descriptor interleave mode mask. Source: TGA image descriptor layout.
const DESCRIPTOR_INTERLEAVE: u8 = 0xc0;
/// RLE packet pixel-count field. Source: TGA RLE packet layout.
const RLE_COUNT_MASK: u8 = 0x7f;
/// RLE packet run flag. Source: TGA RLE packet layout.
const RLE_RUN: u8 = 0x80;

struct Header {
    image_type: u8,
    width: usize,
    height: usize,
    descriptor: u8,
    channels: usize,
    pixels: usize,
    output_bytes: usize,
}

#[derive(Debug, PartialEq, Eq)]
/// Decoded TGA image as top-left RGBA8 pixels.
pub struct TexturePixels {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Row-major top-left RGBA8, retaining 32-bit source alpha exactly.
    pub rgba: Vec<u8>,
}

/// Decode raw/type-2 or RLE/type-10, 24/32-bit TGA without a color map.
/// Both origin flags are normalized. Interleave, nonzero image origins and
/// extension/developer data are outside the supported selected-source contract.
/// Decoded RGBA is bounded to 1 MiB, the measured original-corpus maximum.
pub fn decode_tga(bytes: &[u8]) -> Result<TexturePixels, FormatError> {
    let mut source = Reader::new(bytes, 0, None);
    let header = read_header(&mut source)?;
    let payload_start = source.position();
    validate_payload(&mut source, &header)?;
    let payload_end = source.position();
    validate_tail(&mut source)?;
    decode_pixels(&bytes[payload_start..payload_end], payload_start, &header)
}

fn read_header(source: &mut Reader<'_>) -> Result<Header, FormatError> {
    let header = source.take(18, "TGA header")?;
    if header[1] != 0 {
        return Err(error(1, ErrorKind::Unsupported, "color map"));
    }
    if header[3..8].iter().any(|value| *value != 0) {
        return Err(error(3, ErrorKind::InvalidPayload, "color-map fields without color map"));
    }
    let image_type = header[2];
    if !matches!(image_type, 2 | 10) {
        return Err(error(2, ErrorKind::Unsupported, "TGA image type"));
    }
    if header[8..12].iter().any(|value| *value != 0) {
        return Err(error(8, ErrorKind::Unsupported, "nonzero TGA image origin"));
    }
    let width = usize::from(u16::from_le_bytes([header[12], header[13]]));
    let height = usize::from(u16::from_le_bytes([header[14], header[15]]));
    if width == 0 || height == 0 {
        return Err(error(12, ErrorKind::InvalidLength, "zero TGA dimension"));
    }
    let depth = header[16];
    if !matches!(depth, 24 | 32) {
        return Err(error(16, ErrorKind::Unsupported, "TGA pixel depth"));
    }
    let descriptor = header[17];
    if descriptor & DESCRIPTOR_INTERLEAVE != 0 {
        return Err(error(17, ErrorKind::Unsupported, "TGA interleave"));
    }
    let expected_alpha_bits = if depth == 32 { 8 } else { 0 };
    if descriptor & DESCRIPTOR_ALPHA_BITS != expected_alpha_bits {
        return Err(error(17, ErrorKind::Unsupported, "TGA alpha-attribute bits"));
    }
    let channels = usize::from(depth / 8);
    let pixels = width.checked_mul(height).ok_or_else(|| error(12, ErrorKind::InvalidLength, "TGA pixel count"))?;
    let output_bytes = pixels
        .checked_mul(4)
        .filter(|length| *length <= MAX_RGBA_BYTES)
        .ok_or_else(|| error(12, ErrorKind::InvalidLength, "RGBA output length"))?;
    source.take(usize::from(header[0]), "TGA image ID")?;
    Ok(Header { image_type, width, height, descriptor, channels, pixels, output_bytes })
}

fn validate_payload(source: &mut Reader<'_>, header: &Header) -> Result<(), FormatError> {
    let Header { image_type, channels, pixels, .. } = *header;
    // Validate every input/packet/tail boundary before allocating the output.
    if image_type == 2 {
        let input_bytes =
            pixels.checked_mul(channels).ok_or_else(|| source.error(ErrorKind::InvalidLength, "raw pixel length"))?;
        source.take(input_bytes, "raw pixels")?;
    } else {
        let mut produced = 0;
        while produced < pixels {
            let packet_offset = source.position();
            let packet = source.take(1, "RLE packet header")?[0];
            let count = usize::from(packet & RLE_COUNT_MASK) + 1;
            if count > pixels - produced {
                return Err(error(packet_offset, ErrorKind::InvalidLength, "RLE pixel overrun"));
            }
            let encoded_pixels = if packet & RLE_RUN != 0 { 1 } else { count };
            let input_bytes = encoded_pixels
                .checked_mul(channels)
                .ok_or_else(|| source.error(ErrorKind::InvalidLength, "RLE packet length"))?;
            source.take(input_bytes, "RLE packet pixels")?;
            produced += count;
        }
    }
    Ok(())
}

fn decode_pixels(payload: &[u8], payload_start: usize, header: &Header) -> Result<TexturePixels, FormatError> {
    let Header { image_type, width, height, descriptor, channels, pixels, output_bytes } = *header;
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(output_bytes).map_err(|_| error(12, ErrorKind::InvalidLength, "RGBA output allocation"))?;
    rgba.resize(output_bytes, 0);
    if image_type == 2 {
        for (index, pixel) in payload.chunks_exact(channels).enumerate() {
            put_pixel(&mut rgba, width, height, descriptor, index % width, index / width, rgba_pixel(pixel));
        }
    } else {
        let mut packets = Reader::new(payload, payload_start, None);
        let mut source_x = 0;
        let mut source_y = 0;
        let mut produced = 0;
        while produced < pixels {
            let packet = packets.take(1, "RLE packet header")?[0];
            let count = usize::from(packet & RLE_COUNT_MASK) + 1;
            if packet & RLE_RUN != 0 {
                let pixel = rgba_pixel(packets.take(channels, "RLE run pixel")?);
                for _ in 0..count {
                    put_pixel(&mut rgba, width, height, descriptor, source_x, source_y, pixel);
                    source_x += 1;
                    if source_x == width {
                        source_x = 0;
                        source_y += 1;
                    }
                }
            } else {
                let raw = packets.take(count * channels, "RLE raw pixels")?;
                for pixel in raw.chunks_exact(channels) {
                    put_pixel(&mut rgba, width, height, descriptor, source_x, source_y, rgba_pixel(pixel));
                    source_x += 1;
                    if source_x == width {
                        source_x = 0;
                        source_y += 1;
                    }
                }
            }
            produced += count;
        }
    }
    Ok(TexturePixels { width: width as u32, height: height as u32, rgba })
}

fn validate_tail(source: &mut Reader<'_>) -> Result<(), FormatError> {
    let remaining = source.remaining();
    if remaining == 0 {
        return Ok(());
    }
    if remaining < 26 {
        return Err(source.error(ErrorKind::Truncated, "TGA footer"));
    }
    if remaining != 26 {
        return Err(source.error(ErrorKind::InvalidLength, "TGA trailing payload"));
    }
    let offset = source.position();
    let footer = source.take(26, "TGA footer")?;
    if &footer[8..] != b"TRUEVISION-XFILE.\0" {
        return Err(error(offset + 8, ErrorKind::InvalidPayload, "TGA footer signature"));
    }
    if footer[..8].iter().any(|value| *value != 0) {
        return Err(error(offset, ErrorKind::Unsupported, "TGA footer data offsets"));
    }
    source.finish()
}

fn rgba_pixel(pixel: &[u8]) -> [u8; 4] {
    [pixel[2], pixel[1], pixel[0], if pixel.len() == 4 { pixel[3] } else { 255 }]
}

fn put_pixel(
    rgba: &mut [u8],
    width: usize,
    height: usize,
    descriptor: u8,
    source_x: usize,
    source_y: usize,
    pixel: [u8; 4],
) {
    let x = if descriptor & DESCRIPTOR_RIGHT_ORIGIN != 0 { width - 1 - source_x } else { source_x };
    let y = if descriptor & DESCRIPTOR_TOP_ORIGIN != 0 { source_y } else { height - 1 - source_y };
    let offset = (y * width + x) * 4;
    rgba[offset..offset + 4].copy_from_slice(&pixel);
}

fn error(offset: usize, kind: ErrorKind, field: &'static str) -> FormatError {
    FormatError { offset, tag: None, kind, field }
}
