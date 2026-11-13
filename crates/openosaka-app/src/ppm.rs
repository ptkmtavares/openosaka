//! Binary PPM (P6) writer shared by `play --capture` and the reference-capture tool.
use std::{
    fs::OpenOptions,
    io::{self, BufWriter, Write},
    path::Path,
};

pub(crate) fn write_ppm(path: &Path, width: u32, height: u32, rgba: &[u8]) -> io::Result<()> {
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let mut writer = BufWriter::with_capacity(64 * 1024, file);
    write!(writer, "P6\n{width} {height}\n255\n")?;
    for pixel in rgba.as_chunks::<4>().0 {
        writer.write_all(&pixel[..3])?;
    }
    writer.flush()?;
    Ok(())
}
