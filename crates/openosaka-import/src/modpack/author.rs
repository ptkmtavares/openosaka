//! Author projects and validate or package them without publishing an installed layer.

use super::build::{BuildReport, convert_to, in_mod};
use super::install::{LIMITS, ModSource};
use super::reject;
use crate::Result;
use openosaka_content::{BuildRecord, MANIFEST_FILE, MOD_API};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// Creates an original-free material-patch project in a new directory.
pub fn init(id: &str, directory: &Path) -> Result<()> {
    if !openosaka_content::is_valid_slug(id) {
        return Err(reject(format!("invalid mod ID: {id:?} (use `[a-z0-9][a-z0-9_-]{{0,63}}`)")));
    }
    fs::create_dir(directory)?;
    let models = directory.join("models");
    let manifest = directory.join(MANIFEST_FILE);
    let patch = models.join("OSAKA.materials.toml");
    let mut made_models = false;
    let mut made_manifest = false;
    let mut made_patch = false;
    let result = (|| {
        fs::create_dir(&models)?;
        made_models = true;
        let mut file = OpenOptions::new().write(true).create_new(true).open(&manifest)?;
        made_manifest = true;
        write!(file, "api = {MOD_API}\nid = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\n")?;
        let mut file = OpenOptions::new().write(true).create_new(true).open(&patch)?;
        made_patch = true;
        file.write_all(b"[[material]]\nname = \"maruKage_m0\"\nrgba = [0.2, 0.4, 0.6, 1.0]\n")?;
        Ok(())
    })();
    if result.is_err() {
        if made_patch {
            let _ = fs::remove_file(&patch);
        }
        if made_manifest {
            let _ = fs::remove_file(&manifest);
        }
        if made_models {
            let _ = fs::remove_dir(&models);
        }
        let _ = fs::remove_dir(directory);
    }
    result
}
/// Creates an original-free animated room decoration project.
pub fn init_decor(id: &str, directory: &Path) -> Result<()> {
    if !openosaka_content::is_valid_slug(id) {
        return Err(reject(format!("invalid mod ID: {id:?}")));
    }
    let model = starter_model()?;
    let still = starter_animation(false)?;
    let bob = starter_animation(true)?;
    fs::create_dir(directory)?;
    let mut directories = Vec::new();
    let mut files = Vec::new();
    let result = (|| {
        let entries: Vec<(String, Vec<u8>)> = vec![
            (MANIFEST_FILE.into(), format!("api = {MOD_API}\nid = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\n").into_bytes()),
            ("decor/marker.toml".into(), b"position = [0.0, 25.0, 0.0]\ncycle_ticks = 120\n\n[[animations]]\nclip = \"still\"\nweight = 3\n\n[[animations]]\nclip = \"bob\"\nweight = 1\n".to_vec()),
            (format!("models/openosaka-mod/{id}/decor/marker.glb"), model),
            (format!("anims/openosaka-mod/{id}/decor/marker/still.glb"), still),
            (format!("anims/openosaka-mod/{id}/decor/marker/bob.glb"), bob),
        ];
        for (relative, bytes) in entries {
            let path = directory.join(relative);
            let parent = path.parent().ok_or_else(|| reject("starter path has no parent"))?;
            let mut missing = Vec::new();
            let mut cursor = parent;
            while cursor != directory && !cursor.exists() {
                missing.push(cursor.to_path_buf());
                cursor = cursor.parent().ok_or_else(|| reject("invalid starter directory"))?;
            }
            for dir in missing.into_iter().rev() {
                fs::create_dir(&dir)?;
                directories.push(dir);
            }
            let mut file = OpenOptions::new().write(true).create_new(true).open(&path)?;
            files.push(path);
            file.write_all(&bytes)?;
        }
        Ok(())
    })();
    if result.is_err() {
        for path in files.iter().rev() {
            let _ = fs::remove_file(path);
        }
        for path in directories.iter().rev() {
            let _ = fs::remove_dir(path);
        }
        let _ = fs::remove_dir(directory);
    }
    result
}

/// The starter rule file of `init_rules`: it halves the weight of one candidate of the fallback pick.
const STARTER_RULES: &str = "\
-- Rule files run in file name order, after the game's own rules and the rules of the mods before this one.
-- `data:modify` changes a rule by type and name; `data:extend` adds rules; `data:remove` deletes one.
-- The modding guide lists every type (Rules reference), and `openosaka debug rules types` prints definitions for a
-- Luau language server. `openosaka debug rules diff` shows what the files change.

-- The actor dances half as often as it does without the mod.
data:modify { type = \"choice_record\", name = \"fallback_dance\", weight = 25 }
";

/// Creates an original-free rules project: a manifest and one rule file that changes a weight.
pub fn init_rules(id: &str, directory: &Path) -> Result<()> {
    if !openosaka_content::is_valid_slug(id) {
        return Err(reject(format!("invalid mod ID: {id:?}")));
    }
    fs::create_dir(directory)?;
    let rules = directory.join("rules");
    let manifest = directory.join(MANIFEST_FILE);
    let starter = rules.join("10-fewer-dances.luau");
    let mut made = Vec::new();
    let result = (|| {
        fs::create_dir(&rules)?;
        let mut file = OpenOptions::new().write(true).create_new(true).open(&manifest)?;
        made.push(manifest.clone());
        write!(file, "api = {MOD_API}\nid = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\n")?;
        let mut file = OpenOptions::new().write(true).create_new(true).open(&starter)?;
        made.push(starter.clone());
        file.write_all(STARTER_RULES.as_bytes())?;
        Ok(())
    })();
    if result.is_err() {
        for path in made.iter().rev() {
            let _ = fs::remove_file(path);
        }
        let _ = fs::remove_dir(&rules);
        let _ = fs::remove_dir(directory);
    }
    result
}

/// Creates an original-free action-start sound event project.
pub fn init_sound_event(id: &str, directory: &Path) -> Result<()> {
    if !openosaka_content::is_valid_slug(id) {
        return Err(reject(format!("invalid mod ID: {id:?}")));
    }
    let mut wav = Vec::new();
    let samples = 3840_u32;
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + samples * 2).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&48000_u32.to_le_bytes());
    wav.extend_from_slice(&96000_u32.to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(samples * 2).to_le_bytes());
    for index in 0..samples {
        let t = index as f32 / 48000.0;
        let amplitude = (std::f32::consts::TAU * 660.0 * t).sin() * (1.0 - index as f32 / samples as f32);
        wav.extend_from_slice(&((amplitude * 2048.0) as i16).to_le_bytes());
    }
    fs::create_dir(directory)?;
    let mut directories = Vec::new();
    let mut files = Vec::new();
    let result = (|| {
        let entries = [
            (
                MANIFEST_FILE.to_owned(),
                format!("api = {MOD_API}\nid = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\n").into_bytes(),
            ),
            (
                "rules/sound.luau".to_owned(),
                format!("data:extend {{ {{ type = \"audio_event\", name = \"{id}:tap\", sound = \"openosaka-mod/{id}/tap\", trigger = \"action-start\", action = \"stand\" }} }}\n").into_bytes(),
            ),
            (format!("sounds/openosaka-mod/{id}/tap.wav"), wav),
        ];
        for (relative, bytes) in entries {
            let path = directory.join(relative);
            let mut missing = Vec::new();
            let mut cursor = path.parent().ok_or_else(|| reject("starter path has no parent"))?;
            while cursor != directory && !cursor.exists() {
                missing.push(cursor.to_path_buf());
                cursor = cursor.parent().ok_or_else(|| reject("invalid starter directory"))?;
            }
            for dir in missing.into_iter().rev() {
                fs::create_dir(&dir)?;
                directories.push(dir);
            }
            let mut file = OpenOptions::new().write(true).create_new(true).open(&path)?;
            files.push(path);
            file.write_all(&bytes)?;
        }
        Ok(())
    })();
    if result.is_err() {
        for path in files.iter().rev() {
            let _ = fs::remove_file(path);
        }
        for path in directories.iter().rev() {
            let _ = fs::remove_dir(path);
        }
        let _ = fs::remove_dir(directory);
    }
    result
}

fn starter_model() -> Result<Vec<u8>> {
    use serde_json::json;
    let mut bin = Vec::new();
    for value in [-8.0_f32, 0.0, 0.0, 8.0, 0.0, 0.0, 0.0, 12.0, 0.0] {
        bin.extend_from_slice(&value.to_le_bytes());
    }
    for index in [0_u16, 1, 2] {
        bin.extend_from_slice(&index.to_le_bytes());
    }
    bin.extend_from_slice(&[0, 0]);
    let root = json!({
        "asset": {"version": "2.0"},
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6}],
        "accessors": [
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[-8,0,0],"max":[8,12,0]},
            {"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}
        ],
        "materials": [{"name":"marker","pbrMetallicRoughness":{"baseColorFactor":[0.0,1.0,1.0,1.0]}}],
        "meshes": [{"primitives":[{"attributes":{"POSITION":0},"indices":1,"material":0}]}],
        "nodes": [{"name":"markerRoot","mesh":0}],
        "scenes": [{"nodes":[0]}], "scene": 0
    });
    crate::model::glb(&root, &bin)
}

fn starter_animation(bob: bool) -> Result<Vec<u8>> {
    use serde_json::json;
    let mut bin = Vec::new();
    for value in [0.0_f32, 1.0, 2.0, 0.0, 0.0, 0.0, 0.0, if bob { 4.0 } else { 0.0 }, 0.0, 0.0, 0.0, 0.0] {
        bin.extend_from_slice(&value.to_le_bytes());
    }
    let root = json!({
        "asset":{"version":"2.0"}, "buffers":[{"byteLength":bin.len()}],
        "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":12},{"buffer":0,"byteOffset":12,"byteLength":36}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"SCALAR","min":[0],"max":[2]},
                     {"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"}],
        "nodes":[{"name":"markerRoot"}],
        "animations":[{"samplers":[{"input":0,"output":1,"interpolation":"LINEAR"}],
                       "channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]}]
    });
    crate::model::glb(&root, &bin)
}

fn temporary_directory() -> Result<PathBuf> {
    loop {
        let number = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("openosaka-check-{}-{number}", std::process::id()));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
}

/// Validates a source against its current load-order slot without changing installed mods.
/// If requested, writes a new deterministic ZIP only after the build succeeds.
pub fn check(content_dir: &Path, mods_dir: &Path, source: &Path, pack: Option<&Path>) -> Result<BuildReport> {
    let mut input = ModSource::open(source, LIMITS)?;
    if pack.is_some() && input.is_zip() {
        return Err(reject("--pack requires a folder source"));
    }
    let (manifest, manifest_bytes) = input.manifest()?;
    let temporary = temporary_directory()?;
    let staging = temporary.join("built");
    let result = (|| {
        let report = convert_to(content_dir, mods_dir, &manifest.id, &mut input, &staging)
            .map_err(|error| in_mod(&manifest.id, error))?;
        let record = BuildRecord::read(&staging).map_err(|error| reject(format!("build.toml: {error}")))?;
        if !input.is_zip() {
            let manifest_hash = blake3::hash(&manifest_bytes).to_hex().to_string();
            if !record.sources.iter().any(|entry| entry.path == MANIFEST_FILE && entry.blake3 == manifest_hash) {
                return Err(reject(format!("{MANIFEST_FILE} changed while checking; retry")));
            }
        }
        if let Some(output) = pack {
            pack_folder(source, mods_dir, output, &record)?;
        }
        Ok(report)
    })();
    let cleanup = fs::remove_dir_all(&temporary);
    match (result, cleanup) {
        (Err(error), _) => Err(error),
        (Ok(_), Err(error)) => Err(reject(format!("could not remove {}: {error}", temporary.display()))),
        (Ok(report), Ok(())) => Ok(report),
    }
}

// Canonicalize existing components even when the tail has not been created yet.
fn resolved_path(path: &Path) -> Result<PathBuf> {
    let mut resolved = if path.is_absolute() { PathBuf::new() } else { std::env::current_dir()? };
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => resolved.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Normal(name) => {
                resolved.push(name);
                match fs::symlink_metadata(&resolved) {
                    Ok(_) => resolved = fs::canonicalize(&resolved)?,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }
    Ok(resolved)
}

fn pack_folder(source: &Path, mods_dir: &Path, output: &Path, record: &BuildRecord) -> Result<()> {
    if output.extension().is_none_or(|extension| extension != "zip") {
        return Err(reject("pack destination must have a .zip extension"));
    }
    let root = fs::canonicalize(source)?;
    let parent = output.parent().filter(|path| !path.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let parent = fs::canonicalize(parent)?;
    if parent.starts_with(&root) {
        return Err(reject("pack destination must be outside the source folder"));
    }
    if parent.starts_with(resolved_path(mods_dir)?) {
        return Err(reject("pack destination must be outside the mods directory"));
    }
    let mut input = ModSource::open(source, LIMITS)?;
    let expected: Vec<&str> = record.sources.iter().map(|entry| entry.path.as_str()).collect();
    if input.files().iter().map(String::as_str).ne(expected.iter().copied()) {
        return Err(reject("source files changed while checking; retry"));
    }
    let mut names = HashSet::new();
    for entry in &record.sources {
        if !names.insert(entry.path.to_ascii_lowercase()) {
            return Err(reject(format!("{}: archive member names must be unique ignoring case", entry.path)));
        }
    }
    let file = OpenOptions::new().write(true).create_new(true).open(output)?;
    let result = (|| {
        let mut archive = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for entry in &record.sources {
            let bytes = input.read(&entry.path)?;
            if blake3::hash(&bytes).to_hex().as_str() != entry.blake3 {
                return Err(reject(format!("{} changed while checking; retry", entry.path)));
            }
            archive
                .start_file(&entry.path, options)
                .map_err(|error| reject(format!("{}: {error}", output.display())))?;
            archive.write_all(&bytes)?;
        }
        let current = ModSource::open(source, LIMITS)?;
        if current.files().iter().map(String::as_str).ne(expected.iter().copied()) {
            return Err(reject("source files changed while packing; retry"));
        }
        archive.finish().map_err(|error| reject(format!("{}: {error}", output.display())))?;

        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(output);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_content::SourceHash;

    #[test]
    fn mod_decoration_starter_compiles_and_rejects_broken_declarations() {
        let scratch = openosaka_testkit::Scratch::new("mod-decoration-starter");
        let root: &Path = scratch.as_ref();
        let source = root.join("source");
        let mods = root.join("mods");
        crate::ContentWriter::new(&root.join("base")).unwrap().finish(Vec::new(), Vec::new()).unwrap();
        init_decor("marker", &source).unwrap();
        let report = check(root, &mods, &source, None).expect("original-free starter builds");
        assert!(report.resources.contains(&"decor/marker/marker".to_owned()));
        assert!(report.resources.contains(&"anims/openosaka-mod/marker/decor/marker/bob".to_owned()));
        let declaration = source.join("decor/marker.toml");
        let original = fs::read_to_string(&declaration).unwrap();
        for invalid in [
            original.replace("weight = 3", "weight = 0"),
            original.replace("clip = \"bob\"", "clip = \"still\""),
            original.replace("clip = \"bob\"", "clip = \"missing\""),
            original.replace("25.0", "10001.0"),
        ] {
            fs::write(&declaration, invalid).unwrap();
            assert!(check(root, &mods, &source, None).is_err());
        }
        fs::write(&declaration, original).unwrap();
        fs::write(source.join("mod.toml"), "api = 1\nid = \"marker\"\nname = \"marker\"\nversion = \"1\"\n").unwrap();
        assert!(check(root, &mods, &source, None).is_err());
    }

    #[test]
    fn mod_decoration_accepts_mixed_case_extensions_and_rejects_unbound_material() {
        let scratch = openosaka_testkit::Scratch::new("mod-decoration-extensions");
        let root: &Path = scratch.as_ref();
        let source = root.join("source");
        let mods = root.join("mods");
        crate::ContentWriter::new(&root.join("base")).unwrap().finish(Vec::new(), Vec::new()).unwrap();
        init_decor("marker", &source).unwrap();
        for path in [
            "decor/marker.toml",
            "models/openosaka-mod/marker/decor/marker.glb",
            "anims/openosaka-mod/marker/decor/marker/still.glb",
            "anims/openosaka-mod/marker/decor/marker/bob.glb",
        ] {
            let original = source.join(path);
            let uppercase =
                original.with_extension(original.extension().unwrap().to_str().unwrap().to_ascii_uppercase());
            fs::rename(original, uppercase).unwrap();
        }
        check(root, &mods, &source, None).expect("extensions are case-insensitive");
        let model = source.join("models/openosaka-mod/marker/decor/marker.GLB");
        // Two names that differ in case are two files only on a case-sensitive file system.
        if !cfg!(windows) {
            let duplicate = model.with_extension("glb");
            fs::copy(&model, &duplicate).unwrap();
            assert!(check(root, &mods, &source, None).is_err(), "ambiguous models must be rejected");
            fs::remove_file(duplicate).unwrap();
        }

        let input = fs::read(&model).unwrap();
        let converted = super::super::model_in::convert_bytes(
            "openosaka-mod/marker/decor/marker",
            "glb",
            &input,
            &|_| Err(reject("unexpected companion")),
            &|_| Ok(false),
        )
        .unwrap();
        let (mut json, bin) = openosaka_content::model::glb::parse_glb_chunks("starter", &converted.glb).unwrap();
        json["materials"][0]["extras"]["openosaka"]["resource"] = serde_json::json!("missing");
        fs::write(&model, crate::model::glb(&json, bin).unwrap()).unwrap();
        let error = check(root, &mods, &source, None).unwrap_err().to_string();
        assert!(error.contains("unowned texture"), "{error}");
    }

    #[test]
    fn mod_authoring_starter_and_pack_preserve_sources() {
        let scratch = openosaka_testkit::Scratch::new("mod-authoring");
        let root: &Path = scratch.as_ref();
        let source = root.join("source");
        let mods = root.join("mods");
        init("blue-shadow", &source).expect("starter");
        assert!(init("blue-shadow", &source).is_err());
        let mut input = ModSource::open(&source, LIMITS).expect("source");
        let files = input.files().to_vec();
        let sources = files
            .iter()
            .map(|path| {
                let bytes = input.read(path).expect("member");
                SourceHash { path: path.clone(), blake3: blake3::hash(&bytes).to_hex().to_string() }
            })
            .collect();
        let record = BuildRecord { api: openosaka_content::BUILD_API, importer: String::new(), sources };
        let first = root.join("first.zip");
        let second = root.join("second.zip");
        pack_folder(&source, &mods, &first, &record).expect("pack");
        pack_folder(&source, &mods, &second, &record).expect("pack again");
        assert_eq!(fs::read(&first).unwrap(), fs::read(&second).unwrap());
        assert!(pack_folder(&source, &mods, &first, &record).is_err());
        assert!(pack_folder(&source, &mods, &source.join("nested.zip"), &record).is_err());
        assert_eq!(resolved_path(&mods.join("missing")).unwrap(), mods.join("missing"));
        fs::create_dir(&mods).unwrap();
        let forbidden = mods.join("forbidden.zip");
        assert!(pack_folder(&source, &mods, &forbidden, &record).is_err());
        assert!(!forbidden.exists());
        #[cfg(unix)]
        {
            let alias = root.join("mods-alias");
            std::os::unix::fs::symlink(&mods, &alias).unwrap();
            assert!(pack_folder(&source, &mods, &alias.join("forbidden.zip"), &record).is_err());
            assert!(pack_folder(&source, &alias, &forbidden, &record).is_err());
        }
        #[cfg(target_os = "linux")]
        {
            fs::write(source.join("README.txt"), b"one").unwrap();
            fs::write(source.join("readme.txt"), b"two").unwrap();
            let mut collision_source = ModSource::open(&source, LIMITS).unwrap();
            let collision_files = collision_source.files().to_vec();
            let collision_record = BuildRecord {
                api: openosaka_content::BUILD_API,
                importer: String::new(),
                sources: collision_files
                    .iter()
                    .map(|path| SourceHash {
                        path: path.clone(),
                        blake3: blake3::hash(&collision_source.read(path).unwrap()).to_hex().to_string(),
                    })
                    .collect(),
            };
            let collision = root.join("collision.zip");
            assert!(pack_folder(&source, &mods, &collision, &collision_record).is_err());
            assert!(!collision.exists());
            fs::remove_file(source.join("README.txt")).unwrap();
            fs::remove_file(source.join("readme.txt")).unwrap();
        }
        fs::write(source.join("models/OSAKA.materials.toml"), b"changed").unwrap();
        let changed = root.join("changed.zip");
        assert!(pack_folder(&source, &mods, &changed, &record).is_err());
        assert!(!changed.exists());
    }
}
