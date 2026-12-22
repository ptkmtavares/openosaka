//! `mod export`: a resource of the content the game plays (the base and the applied mods) as a file that any editor
//! opens, a texture or UI image as PNG and a sound as WAV, to draw or cut a replacement over it.

use super::{lint, reject, wav_out};
use crate::Result;
use openosaka_content::ContentStore;
use std::io::Write;
use std::path::Path;

/// What [`export`] wrote.
#[derive(Debug)]
pub struct Exported {
    /// The resource, spelled as the content spells it.
    pub logical: String,
    /// The size of the image in pixels, or the channels, rate and length of the sound.
    pub summary: String,
}

/// Writes `resource` (`textures/NAME`, `ui/NAME` or `sounds/NAME`, matched without regard to case) to `file`, which must
/// not exist: an image as 8-bit PNG (a `ui/clip_N` mask in grey), a sound as PCM16 WAV.
///
/// # Errors
///
/// The content does not open, holds no such resource, or `file` cannot be created.
pub fn export(content_dir: &Path, mods_dir: &Path, resource: &str, file: &Path) -> Result<Exported> {
    let opened = ContentStore::open_with_mods(content_dir, mods_dir)
        .map_err(|e| reject(format!("base content at {}: {e}; run `openosaka import` first", content_dir.display())))?;
    let resolution = openosaka_rules::resolve(&opened).map_err(|e| reject(e.to_string()))?;
    let store = resolution.content(&opened);
    let unknown = || reject(format!("{resource}: export takes `textures/<name>`, `ui/<name>` or `sounds/<name>`"));
    let (directory, _) = resource.split_once('/').ok_or_else(unknown)?;
    let directory = directory.to_ascii_lowercase();
    if !matches!(directory.as_str(), "textures" | "ui" | "sounds") {
        return Err(unknown());
    }
    let Some(logical) = store.canonical_name(resource).map(str::to_owned) else {
        let candidates = store.list_prefix(&format!("{directory}/"));
        return Err(reject(format!(
            "no `{resource}` in the content{}",
            lint::suggestion(resource, candidates.into_iter())
        )));
    };
    let name = logical.split_once('/').map_or(logical.as_str(), |(_, name)| name);
    let failed = |e: openosaka_content::ContentError| reject(format!("{logical}: {e}"));
    let (bytes, summary) = if directory == "sounds" {
        let sound = store.load_sound(name).map_err(failed)?;
        let frames = sound.samples.len() / usize::from(sound.channels.max(1));
        let summary = format!(
            "{} channel(s), {} Hz, {:.2} s",
            sound.channels,
            sound.sample_rate,
            frames as f64 / f64::from(sound.sample_rate)
        );
        (wav_out::pcm16(sound.channels, sound.sample_rate, &sound.samples)?, summary)
    } else if let Some(size) = name.strip_prefix("clip_").and_then(|size| size.parse().ok()) {
        let mask = store.load_clip_mask(size).map_err(failed)?;
        let width = mask.width as usize;
        let mut grey = vec![0; width * mask.height as usize];
        for (row, runs) in grey.chunks_exact_mut(width.max(1)).zip(mask.rows()) {
            for &(start, end) in runs {
                if let Some(run) = row.get_mut(start as usize..end as usize) {
                    run.fill(u8::MAX);
                }
            }
        }
        (png(mask.width, mask.height, png::ColorType::Grayscale, &grey)?, format!("{}x{}", mask.width, mask.height))
    } else {
        let image =
            if directory == "ui" { store.load_ui_image(name) } else { store.load_texture(name) }.map_err(failed)?;
        let summary = format!("{}x{}", image.width, image.height);
        (png(image.width, image.height, png::ColorType::Rgba, image.base_rgba())?, summary)
    };
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(file);
    written.and_then(|mut out| out.write_all(&bytes)).map_err(|e| reject(format!("{}: {e}", file.display())))?;
    Ok(Exported { logical, summary })
}

fn png(width: u32, height: u32, color: png::ColorType, pixels: &[u8]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(pixels))
        .map_err(|e| reject(format!("encoding PNG: {e}")))?;
    Ok(bytes)
}
