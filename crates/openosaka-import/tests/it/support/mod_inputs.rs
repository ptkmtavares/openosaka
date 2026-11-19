//! Helpers of the `mod_inputs` tests shared by the tier-1 and tier-2 cases.
use crate::support::modpack::Scratch;
use openosaka_import::modpack::{self};
use std::path::PathBuf;

/// `bytes` written as `scratch/<name>`.
pub(crate) fn file(scratch: &Scratch, name: &str, bytes: &[u8]) -> PathBuf {
    let path = scratch.root.join("files").join(name);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
    std::fs::write(&path, bytes).expect("write file");
    path
}

pub(crate) fn texture(scratch: &Scratch, logical: &str, name: &str, bytes: &[u8]) -> openosaka_import::Result<Vec<u8>> {
    modpack::convert_texture(logical, &file(scratch, name, bytes))
}

pub(crate) fn sound(scratch: &Scratch, logical: &str, name: &str, bytes: &[u8]) -> openosaka_import::Result<Vec<u8>> {
    modpack::convert_sound(logical, &file(scratch, name, bytes))
}

/// A raw 8-bit test image of one PNG colour type, written out by [`Img::png`].
pub(crate) struct Img {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) color: png::ColorType,
    pub(crate) data: Vec<u8>,
}

impl Img {
    /// The image whose pixel (`x`, `y`) is `pixel(x, y)`: `N` samples, as many as `color` has (the encoder refuses a mismatch).
    pub(crate) fn from_fn<const N: usize>(
        width: u32,
        height: u32,
        color: png::ColorType,
        pixel: impl Fn(u32, u32) -> [u8; N],
    ) -> Self {
        let pixel = &pixel;
        let data = (0..height).flat_map(|y| (0..width).flat_map(move |x| pixel(x, y))).collect();
        Self { width, height, color, data }
    }

    /// Fully transparent black RGBA.
    pub(crate) fn blank(width: u32, height: u32) -> Self {
        Self::from_fn(width, height, png::ColorType::Rgba, |_, _| [0; 4])
    }

    pub(crate) fn png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(self.color);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("PNG header");
        writer.write_image_data(&self.data).expect("encode PNG");
        writer.finish().expect("finish PNG");
        out
    }
}

/// Smooth opaque gradient (UASTC reaches its 40 dB floor on it) with an optional alpha ramp.
pub(crate) fn gradient(width: u32, height: u32, alpha: bool) -> Img {
    Img::from_fn(width, height, png::ColorType::Rgba, |x, y| {
        let a = if alpha { (x * 255 / (width - 1)) as u8 } else { 255 };
        [(x * 255 / (width - 1)) as u8, (y * 255 / (height - 1)) as u8, 128 + ((x + y) % 32) as u8, a]
    })
}

/// The KTX2 header's VkFormat (`None` = UASTC) and level count.
pub(crate) fn ktx2_format(bytes: &[u8]) -> (Option<ktx2::Format>, usize) {
    let reader = ktx2::Reader::new(bytes).expect("ktx2");
    (reader.header().format, reader.levels().count())
}

pub(crate) fn sine(rate: u32, channels: u16, seconds: f64) -> Vec<i16> {
    let frames = (f64::from(rate) * seconds) as usize;
    (0..frames)
        .flat_map(|n| {
            let value = ((n as f64 * 440.0 * std::f64::consts::TAU / f64::from(rate)).sin() * 12_000.0) as i16;
            std::iter::repeat_n(value, usize::from(channels))
        })
        .collect()
}

/// A canonical PCM16 WAV; `declared_frames` overrides the length the header claims.
pub(crate) fn wav_declaring(channels: u16, rate: u32, samples: &[i16], declared_frames: Option<usize>) -> Vec<u8> {
    let data_len = declared_frames.map_or(samples.len() * 2, |frames| frames * usize::from(channels) * 2) as u32;
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

pub(crate) fn wav(channels: u16, rate: u32, samples: &[i16]) -> Vec<u8> {
    wav_declaring(channels, rate, samples, None)
}
