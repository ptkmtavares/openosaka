//! Synthetic sound inputs and a mod layer written the way `mod build` leaves it.

use std::path::Path;

use openosaka_content::{BuildRecord, SourceHash, hash_file};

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
    std::fs::write(
        built.join("mod.toml"),
        format!("api = {}\nid = \"{id}\"\nname = \"Sounds\"\nversion = \"1.0.0\"\n", openosaka_content::MOD_API),
    )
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
    BuildRecord {
        api: openosaka_content::BUILD_API,
        importer: "audio-test-fixture".to_owned(),
        sources: recorded,
        warnings: Vec::new(),
    }
    .write(&built)
    .expect("build.toml");
    std::fs::write(root.join("mods/order.txt"), format!("{id}\n")).expect("order.txt");
}
