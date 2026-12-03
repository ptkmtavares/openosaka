//! Binary PPM (P6) writer shared by `play --capture` and the reference-capture tool.
use std::{
    fs::OpenOptions,
    io::{self, BufWriter, Write},
    path::Path,
};

/// Writes top-to-bottom RGB rows, dropping alpha and refusing to replace an existing file.
pub(crate) fn write_ppm(path: &Path, width: u32, height: u32, rgba: &[u8]) -> io::Result<()> {
    let row_bytes = usize::try_from(width).ok().and_then(|width| width.checked_mul(4));
    let expected = row_bytes.and_then(|row| usize::try_from(height).ok().and_then(|height| row.checked_mul(height)));
    if expected != Some(rgba.len()) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "RGBA buffer size does not match image dimensions"));
    }
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let mut writer = BufWriter::with_capacity(64 * 1024, file);
    write!(writer, "P6\n{width} {height}\n255\n")?;
    for pixel in rgba.as_chunks::<4>().0 {
        writer.write_all(&pixel[..3])?;
    }
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_testkit::Scratch;

    #[test]
    fn image_size_is_checked_before_creating_the_file() {
        let scratch = Scratch::new("ppm-size");
        let path = scratch.join("image.ppm");
        assert_eq!(write_ppm(&path, 2, 1, &[0; 4]).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert!(!path.exists());
        write_ppm(&path, 2, 1, &[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"P6\n2 1\n255\n\x01\x02\x03\x05\x06\x07");
        assert_eq!(write_ppm(&path, 2, 1, &[0; 8]).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    }
}
