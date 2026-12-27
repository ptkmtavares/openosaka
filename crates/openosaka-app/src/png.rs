//! 8-bit RGBA PNG encoding for the screenshots, and the pixel buffer the `debug` tools decode, crop, paste into,
//! compare and save. The `png` crate does the codec; this module adds only the buffer and its few operations.
use std::io::Write;
#[cfg(feature = "debug")]
use std::{fs::File, io::BufWriter, path::Path};

/// Writes `rgba` (`size.0 * size.1` pixels of 8-bit RGBA, rows top to bottom) to `out` as a PNG. The fast compression
/// takes about a thirtieth of the time of the crate's default on frames of the game, for files about 7% larger.
pub(crate) fn encode(out: impl Write, size: (u32, u32), rgba: &[u8]) -> Result<(), String> {
    let mut encoder = ::png::Encoder::new(out, size.0, size.1);
    encoder.set_color(::png::ColorType::Rgba);
    encoder.set_depth(::png::BitDepth::Eight);
    encoder.set_compression(::png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
    writer.write_image_data(rgba).map_err(|error| error.to_string())?;
    writer.finish().map_err(|error| error.to_string())
}

/// Bytes per RGBA8 pixel.
#[cfg(feature = "debug")]
const CHANNELS: usize = 4;

/// Most bytes a decoded image may take. The `debug` tools decode captured frames (a few thousand pixels a side at most)
/// and the files `debug compare` is given, whose header can claim any size: the refusal comes before the allocation.
#[cfg(feature = "debug")]
const MAX_DECODED_BYTES: usize = 1 << 29;

/// An 8-bit RGBA image: `width * height` pixels, rows top to bottom.
#[cfg(feature = "debug")]
#[derive(Clone)]
pub(crate) struct Rgba {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

#[cfg(feature = "debug")]
impl Rgba {
    /// An image of `width` x `height` pixels, all `pixel`.
    pub(crate) fn filled(width: u32, height: u32, pixel: [u8; 4]) -> Self {
        let count = width as usize * height as usize;
        Self { width, height, data: pixel.repeat(count) }
    }

    /// Image width in pixels.
    pub(crate) fn width(&self) -> u32 {
        self.width
    }

    /// Image height in pixels.
    pub(crate) fn height(&self) -> u32 {
        self.height
    }

    /// Image width and height in pixels.
    pub(crate) fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The pixel at (`x`, `y`), which must lie inside the image.
    pub(crate) fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        self.data.as_chunks::<CHANNELS>().0[self.index(x, y)]
    }

    /// Sets the pixel at (`x`, `y`), which must lie inside the image.
    pub(crate) fn set_pixel(&mut self, x: u32, y: u32, pixel: [u8; 4]) {
        let index = self.index(x, y);
        self.data.as_chunks_mut::<CHANNELS>().0[index] = pixel;
    }

    /// Every pixel as `(x, y, pixel)`, row by row.
    pub(crate) fn pixels(&self) -> impl Iterator<Item = (u32, u32, [u8; 4])> {
        let width = self.width as usize;
        self.data.as_chunks::<CHANNELS>().0.iter().enumerate().map(move |(index, &pixel)| {
            // Both quotients are below the image's own `u32` sides.
            ((index % width) as u32, (index / width) as u32, pixel)
        })
    }

    /// The `width` x `height` rectangle whose top-left corner is (`x`, `y`); `None` when it leaves the image.
    pub(crate) fn crop(&self, x: u32, y: u32, width: u32, height: u32) -> Option<Self> {
        let fits = x.checked_add(width).is_some_and(|right| right <= self.width)
            && y.checked_add(height).is_some_and(|bottom| bottom <= self.height);
        if !fits {
            return None;
        }
        let row_bytes = width as usize * CHANNELS;
        let mut data = Vec::with_capacity(row_bytes * height as usize);
        for row in y..y + height {
            let start = (row as usize * self.width as usize + x as usize) * CHANNELS;
            data.extend_from_slice(&self.data[start..start + row_bytes]);
        }
        Some(Self { width, height, data })
    }

    /// The image with every pixel repeated `factor` times along each axis (nearest neighbour); `None` when the result
    /// would not fit the address space or `factor` is 0.
    pub(crate) fn zoomed(&self, factor: u32) -> Option<Self> {
        let (width, height) = (self.width.checked_mul(factor)?, self.height.checked_mul(factor)?);
        if factor == 0 || (width as usize).checked_mul(height as usize)?.checked_mul(CHANNELS).is_none() {
            return None;
        }
        let mut out = Self::filled(width, height, [0; 4]);
        for (x, y, pixel) in self.pixels() {
            for dy in 0..factor {
                for dx in 0..factor {
                    out.set_pixel(x * factor + dx, y * factor + dy, pixel);
                }
            }
        }
        Some(out)
    }

    /// Copies `source` with its top-left corner at (`x`, `y`); what falls outside this image is dropped.
    pub(crate) fn paste(&mut self, source: &Self, x: u32, y: u32) {
        if x >= self.width || y >= self.height {
            return;
        }
        let columns = source.width.min(self.width - x) as usize * CHANNELS;
        let rows = source.height.min(self.height - y) as usize;
        for row in 0..rows {
            let from = row * source.width as usize * CHANNELS;
            let to = ((y as usize + row) * self.width as usize + x as usize) * CHANNELS;
            self.data[to..to + columns].copy_from_slice(&source.data[from..from + columns]);
        }
    }

    /// Writes the image to `path` as a PNG.
    pub(crate) fn save(&self, path: &Path) -> Result<(), String> {
        let file = File::create(path).map_err(|error| format!("{}: {error}", path.display()))?;
        encode(BufWriter::new(file), self.dimensions(), &self.data)
            .map_err(|error| format!("{}: {error}", path.display()))
    }

    /// Decodes a PNG of any colour type and depth to 8-bit RGBA (only the first frame of an animation).
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut decoder = ::png::Decoder::new(std::io::Cursor::new(bytes));
        // Palette, tRNS, grayscale and 16-bit inputs come out as 8-bit with an alpha channel: RGBA or gray + alpha.
        decoder.set_transformations(::png::Transformations::normalize_to_color8() | ::png::Transformations::ALPHA);
        let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
        let (width, height) = reader.info().size();
        let within_limit = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(CHANNELS))
            .is_some_and(|size| size <= MAX_DECODED_BYTES);
        let size =
            reader.output_buffer_size().filter(|&size| within_limit && size <= MAX_DECODED_BYTES).ok_or_else(|| {
                format!("the {width}x{height} image is over the {} MiB decode limit", MAX_DECODED_BYTES >> 20)
            })?;
        let mut data = vec![0; size];
        let frame = reader.next_frame(&mut data).map_err(|error| error.to_string())?;
        data.truncate(frame.buffer_size());
        match frame.color_type {
            ::png::ColorType::Rgba => {}
            ::png::ColorType::GrayscaleAlpha => {
                data = data.as_chunks::<2>().0.iter().flat_map(|&[gray, alpha]| [gray, gray, gray, alpha]).collect();
            }
            other => return Err(format!("the decoder returned {other:?} pixels, not RGBA")),
        }
        Ok(Self { width: frame.width, height: frame.height, data })
    }

    fn index(&self, x: u32, y: u32) -> usize {
        y as usize * self.width as usize + x as usize
    }
}

#[cfg(test)]
#[cfg(feature = "debug")]
mod tests {
    use super::*;

    #[test]
    fn crop_and_paste_preserve_pixels_and_clip_at_image_edges() {
        let mut image = Rgba::filled(3, 2, [8, 9, 10, 255]);
        image.set_pixel(2, 1, [1, 2, 3, 4]);
        let crop = image.crop(1, 1, 2, 1).unwrap();
        assert_eq!(crop.pixel(1, 0), [1, 2, 3, 4]);
        assert!(image.crop(2, 1, 2, 1).is_none());
        assert!(image.crop(u32::MAX, 0, 1, 1).is_none());
        let mut target = Rgba::filled(2, 2, [0, 0, 0, 255]);
        target.paste(&image, 1, 1);
        assert_eq!(target.pixel(1, 1), [8, 9, 10, 255]);
        target.paste(&crop, 1, 1);
        assert_eq!(target.pixel(1, 1), crop.pixel(0, 0));
    }

    #[test]
    fn grayscale_alpha_png_decodes_to_rgba() {
        let mut bytes = Vec::new();
        {
            let mut encoder = ::png::Encoder::new(&mut bytes, 1, 1);
            encoder.set_color(::png::ColorType::GrayscaleAlpha);
            encoder.set_depth(::png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[42, 128]).unwrap();
            writer.finish().unwrap();
        }
        assert_eq!(Rgba::decode(&bytes).unwrap().pixel(0, 0), [42, 42, 42, 128]);
    }

    #[test]
    fn grayscale_image_exceeding_rgba_limit_is_rejected_before_decoding() {
        let mut bytes = Vec::new();
        {
            let mut encoder = ::png::Encoder::new(&mut bytes, 16_384, 8_193);
            encoder.set_color(::png::ColorType::GrayscaleAlpha);
            encoder.set_depth(::png::BitDepth::Eight);
            let _writer = encoder.write_header().unwrap();
        }
        // Dropping the encoder closes the file; put IDAT before its IEND.
        bytes.truncate(bytes.len() - 12);
        // Empty IDAT lets the decoder read the header without allocating the advertised image.
        bytes.extend_from_slice(&[0, 0, 0, 0, b'I', b'D', b'A', b'T', 0x35, 0xaf, 0x06, 0x1e]);
        let error = Rgba::decode(&bytes).err().unwrap();
        assert!(error.contains("decode limit"), "{error}");
    }
}
