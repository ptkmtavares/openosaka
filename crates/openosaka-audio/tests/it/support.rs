//! Synthetic sound inputs and a mod layer written the way `mod build` leaves it.

use std::path::Path;

use openosaka_content::{BuildRecord, SourceHash, hash_file};

/// Canonical PCM16 mono WAV of a 440 Hz tone, 0.2 s at 22.05 kHz.
pub(crate) fn tone_wav() -> Vec<u8> {
    let samples: Vec<i16> = (0..4410)
        .map(|n| ((f64::from(n) * 440.0 * std::f64::consts::TAU / 22_050.0).sin() * 10_000.0) as i16)
        .collect();
    let data_len = (samples.len() * 2) as u32;
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for field in [
        16u32.to_le_bytes().to_vec(),
        1u16.to_le_bytes().to_vec(),
        1u16.to_le_bytes().to_vec(),
        22_050u32.to_le_bytes().to_vec(),
        44_100u32.to_le_bytes().to_vec(),
        2u16.to_le_bytes().to_vec(),
        16u16.to_le_bytes().to_vec(),
    ] {
        out.extend_from_slice(&field);
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

/// Writes a fresh mod layer as `mod build` leaves it, through openosaka-content's public contract: the source folder
/// holds `sources` (their digests go to `build.toml`), and the built layer holds one Opus file per `sounds` entry.
pub(crate) fn write_mod_layer(root: &Path, id: &str, sources: &[(&str, Vec<u8>)], sounds: &[(&str, Vec<u8>)]) {
    let source = root.join("mods").join(id);
    let built = root.join("mods/.built").join(id);
    let recorded: Vec<SourceHash> = sources
        .iter()
        .map(|(rel, bytes)| {
            let path = source.join(rel);
            std::fs::create_dir_all(path.parent().expect("a file has a directory")).expect("source dir");
            std::fs::write(&path, bytes).expect("source file");
            SourceHash { path: (*rel).to_owned(), blake3: hash_file(&path).expect("hash the source") }
        })
        .collect();
    std::fs::create_dir_all(built.join("sounds")).expect("layer dirs");
    std::fs::write(built.join("mod.toml"), format!("api = 1\nid = \"{id}\"\nname = \"Sounds\"\nversion = \"1.0.0\"\n"))
        .expect("mod.toml");
    let mut manifest = String::from("format = 1\ncursors = []\n");
    for (name, bytes) in sounds {
        let file = built.join(format!("sounds/{name}.opus"));
        std::fs::write(&file, bytes).expect("sound");
        let digest = hash_file(&file).expect("hash the sound");
        manifest.push_str(&format!(
            "\n[[resources]]\nlogical = \"sounds/{name}\"\nfile = \"sounds/{name}.opus\"\nblake3 = \"{digest}\"\n"
        ));
    }
    std::fs::write(built.join("content.toml"), manifest).expect("content.toml");
    BuildRecord { api: 1, importer: "audio-test-fixture".to_owned(), sources: recorded }
        .write(&built)
        .expect("build.toml");
    std::fs::write(root.join("mods/order.txt"), format!("{id}\n")).expect("order.txt");
}
