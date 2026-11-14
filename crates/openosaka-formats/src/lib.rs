//! Checked parsers for the original Osaka file formats plus the save codecs.
//!
//! Modules: `hgm` (models), `hga` (animations), `tga` (textures), `save` (original `tsu_han.dat`), `native_save`
//! (modern profile image), `pe_resource` (EXE resources), plus the pack container decoder and the clipper mask.
//! Used by `openosaka-import` (the only reader of the original game) and, for the saves only, by `openosaka-runtime`.
//! Depends only on `openosaka-core` (save item types); never on platform, GPU or audio code.
mod clipper;
mod container;
pub mod hga;
pub mod hgm;
pub mod native_save;
pub mod pe_resource;
pub mod save;
pub mod tga;
pub use clipper::{CLIPPER_KEY, ClipMask, ClipperError, parse_clipper};
pub use container::decode_pack;
pub use hga::{Hga, parse_hga};
pub use hgm::{Hgm, parse_hgm, parse_hgm_with_texture_imports};
pub use tga::{TexturePixels, decode_tga};

/// Green colour key (`0x00ff00`) that marks transparent pixels: clipper window masks and the startup bitmap's
/// window region both treat exactly this colour as outside the shape. `[0, 255, 0]` is identical in RGB and BGR order.
pub(crate) const COLOUR_KEY: [u8; 3] = [0, 255, 0];
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Category of a parse failure.
pub enum ErrorKind {
    /// Input ended before the field was complete.
    Truncated,
    /// A length or count is out of range.
    InvalidLength,
    /// Payload bytes are malformed or fail a check.
    InvalidPayload,
    /// A reference to another record does not resolve.
    InvalidReference,
    /// Recognised but not implemented.
    Unsupported,
}
#[derive(Debug, Clone, PartialEq, Eq)]
/// Parse failure with its byte offset, optional tag and failing field.
pub struct FormatError {
    /// Byte offset where parsing failed.
    pub offset: usize,
    /// Record tag, if one applies.
    pub tag: Option<u32>,
    /// Failure category.
    pub kind: ErrorKind,
    /// Name of the field that failed.
    pub field: &'static str,
}
impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} at +0x{:x}, tag {:?}: {}", self.kind, self.offset, self.tag, self.field)
    }
}
impl std::error::Error for FormatError {}

pub(crate) struct Reader<'a> {
    pub(crate) bytes: &'a [u8],
    pub(crate) position: usize,
    pub(crate) base: usize,
    pub(crate) tag: Option<u32>,
}
impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8], base: usize, tag: Option<u32>) -> Self {
        Self { bytes, position: 0, base, tag }
    }
    pub(crate) fn remaining(&self) -> usize {
        self.bytes.len() - self.position
    }
    pub(crate) fn error(&self, kind: ErrorKind, field: &'static str) -> FormatError {
        FormatError { offset: self.base + self.position, tag: self.tag, kind, field }
    }
    pub(crate) fn take(&mut self, count: usize, field: &'static str) -> Result<&'a [u8], FormatError> {
        if count > self.remaining() {
            return Err(self.error(ErrorKind::Truncated, field));
        }
        let start = self.position;
        self.position += count;
        Ok(&self.bytes[start..self.position])
    }
    pub(crate) fn u32(&mut self, field: &'static str) -> Result<u32, FormatError> {
        let b = self.take(4, field)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub(crate) fn f32(&mut self, field: &'static str) -> Result<f32, FormatError> {
        Ok(f32::from_bits(self.u32(field)?))
    }
    pub(crate) fn floats<const N: usize>(&mut self, field: &'static str) -> Result<[f32; N], FormatError> {
        let mut result = [0.0; N];
        for value in &mut result {
            *value = self.f32(field)?;
        }
        Ok(result)
    }
    pub(crate) fn string(&mut self, field: &'static str) -> Result<&'a str, FormatError> {
        let start = self.position;
        let length = self.bytes[start..]
            .iter()
            .position(|value| *value == 0)
            .ok_or_else(|| self.error(ErrorKind::Truncated, field))?;
        let extent =
            length.checked_add(4).map(|value| value & !3).ok_or_else(|| self.error(ErrorKind::InvalidLength, field))?;
        let bytes = self.take(extent, field)?;
        std::str::from_utf8(&bytes[..length]).map_err(|_| FormatError {
            offset: self.base + start,
            tag: self.tag,
            kind: ErrorKind::InvalidPayload,
            field,
        })
    }
    pub(crate) fn count(&mut self, element_bytes: usize, field: &'static str) -> Result<usize, FormatError> {
        let count = self.u32(field)? as usize;
        if element_bytes == 0 || count > self.remaining() / element_bytes {
            return Err(self.error(ErrorKind::InvalidLength, field));
        }
        Ok(count)
    }
    pub(crate) fn finish(&self) -> Result<(), FormatError> {
        if self.remaining() == 0 { Ok(()) } else { Err(self.error(ErrorKind::InvalidLength, "unconsumed payload")) }
    }
}
