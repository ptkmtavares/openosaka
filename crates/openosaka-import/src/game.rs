//! Whole-game import: reads every pack the catalog names, converts it and publishes `<content>/base` atomically.

use crate::GameSource;
use crate::original::hga::parse_hga;
use crate::original::hgm::{Hgm, parse_hgm_with_texture_imports};
use crate::original::tga::decode_tga;
use crate::source::catalog::PACKS;
use crate::source::price_glyphs::price_atlas;
use crate::source::sound_catalog::{SOUND00, SOUND01};
use crate::source::{DecodedPack, SourcePacks};
use crate::{
    ContentManifest, ContentWriter, ImportError, Result, SourceFile, encode_lossless_rgba_no_mips, encode_opus,
    encode_texture, group_to_glb, import_ui, model_to_glb,
};
use openosaka_content::contract::{CARD_SIZE, CARD_TEXTURE, PRICE_GLYPHS_TEXTURE};
use openosaka_content::texture::decode_ktx2_rgba;
use openosaka_core::fs::replace_dir;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, OpenOptions};
use std::num::NonZero;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The only catalog "model" that is not an HGM (the screensaver has its own format); it is covered by its pack's hash.
const NOT_HGM: &str = "SCREENSAVER";

fn core_err(e: impl std::fmt::Display) -> ImportError {
    ImportError::Format(e.to_string())
}

/// Every catalog texture as `(pack file, member name)` in catalog order.
fn texture_members() -> impl Iterator<Item = (&'static str, &'static str)> {
    PACKS
        .iter()
        .filter(|p| p.file.starts_with("model/texture"))
        .flat_map(|p| p.entries.iter().map(move |e| (p.file, e.name)))
}

/// Every HGM model name in catalog order (`SCREENSAVER`, which is not an HGM, excluded).
pub fn model_names() -> Vec<&'static str> {
    PACKS
        .iter()
        .filter(|p| p.file.starts_with("model/model"))
        .flat_map(|p| p.entries.iter().map(|e| e.name))
        .filter(|n| *n != NOT_HGM)
        .collect()
}

/// Maps an HGM texture filename or resource name (`foo.tga` / `FOO`) to its catalog texture name, with the scene's
/// `resource_key` rule (`.` becomes `_`). `osaka_face.tga` is the numbered face sequence `OSAKA_FACE_1..12`
/// (selected at run time by the `osaka_face` clip channel); the glTF material references frame 1 as its preview.
fn texture_logical<'a>(known: &'a BTreeSet<&'static str>) -> impl Fn(&str) -> Option<String> + 'a {
    move |texture| {
        let upper = texture.to_ascii_uppercase();
        let stem = upper.strip_suffix(".TGA").unwrap_or(&upper).replace('.', "_");
        let stem = if stem == "OSAKA_FACE" { "OSAKA_FACE_1".to_owned() } else { stem };
        known.get(stem.as_str()).map(|n| (*n).to_owned())
    }
}

/// Header byte holding the pixel depth of a TGA image (Truevision TGA header, offset 16).
const TGA_PIXEL_DEPTH_AT: usize = 16;
/// Pixel depth of a TGA with an alpha channel (32 bits: BGRA).
const TGA_ALPHA_DEPTH: u8 = 32;
/// Floats per transform record: the nine scalars read into `Transform::scalars` by `original::hgm`.
const TRANSFORM_SCALARS: usize = 9;
/// Runs `f` over `items` on one thread per core, each taking the next item as soon as it is free (a texture can cost a
/// hundred times another); results come back in input order, so the output does not depend on the schedule.
fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let workers = std::thread::available_parallelism().map_or(1, NonZero::get).min(items.len());
    let next = AtomicUsize::new(0);
    let mut results = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(index) else { break done };
                        done.push((index, f(item)));
                    }
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p))).collect::<Vec<_>>()
    });
    results.sort_unstable_by_key(|&(index, _)| index);
    results.into_iter().map(|(_, result)| result).collect()
}

/// Reads `game/rel` once; the returned hash describes exactly the returned bytes.
fn read_hashed(game: &GameSource, rel: &str) -> Result<(SourceFile, Vec<u8>)> {
    let bytes = game.read(rel)?;
    Ok((SourceFile { path: rel.to_owned(), blake3: blake3::hash(&bytes).to_hex().to_string() }, bytes))
}

/// Absolute path with its longest existing prefix canonicalized (symlinks resolved); the not-yet-existing tail is kept.
fn resolve(path: &Path) -> Result<PathBuf> {
    let abs = std::path::absolute(path)?;
    let mut existing = abs.clone();
    let mut tail = Vec::new();
    while std::fs::symlink_metadata(&existing).is_err() {
        match existing.components().next_back() {
            Some(Component::Normal(name)) => tail.push(name.to_owned()),
            _ => return Err(ImportError::Contract(format!("cannot resolve {}", abs.display()))),
        }
        existing.pop();
    }
    if tail.iter().any(|n| n == "..") {
        return Err(ImportError::Contract(format!("{} has a `..` component below its existing part", abs.display())));
    }
    let mut resolved = existing.canonicalize()?;
    resolved.extend(tail.iter().rev());
    Ok(resolved)
}

/// Whether `path` resolves to `root` or somewhere under it (symlinks of the existing part resolved).
pub fn is_within(path: &Path, root: &Path) -> Result<bool> {
    Ok(resolve(path)?.starts_with(resolve(root)?))
}

fn fail_duplicates(kind: &str, seen: BTreeMap<String, Vec<String>>) -> Result<()> {
    let dups: Vec<String> = seen
        .into_iter()
        .filter(|(_, places)| places.len() > 1)
        .map(|(name, places)| format!("{name} in {}", places.join(", ")))
        .collect();
    if dups.is_empty() {
        Ok(())
    } else {
        Err(ImportError::Contract(format!("duplicate {kind} names: {}", dups.join("; "))))
    }
}

/// Result of a successful [`import_game`].
pub struct ImportOutcome {
    /// The content manifest written for the imported base.
    pub manifest: ContentManifest,
    /// Non-fatal problems (leftovers that could not be removed).
    pub warnings: Vec<String>,
}

/// Removes `base.tmp-*` / `base.old-*` directories a killed earlier import left in `content`.
fn remove_stale(content: &Path, warnings: &mut Vec<String>) -> Result<()> {
    for entry in std::fs::read_dir(content)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !(name.starts_with("base.tmp-") || name.starts_with("base.old-")) {
            continue;
        }
        if let Err(e) = std::fs::remove_dir_all(entry.path()) {
            warnings.push(format!("could not remove stale {}: {e}", entry.path().display()));
        }
    }
    Ok(())
}

fn import_lock(content: &Path) -> Result<fs::File> {
    let path = content.join(".import.lock");
    match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.file_type().is_file() => {
            return Err(ImportError::Contract(format!("{}: not a regular file", path.display())));
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let file = OpenOptions::new().write(true).create(true).truncate(false).open(&path)?;
    if !file.metadata()?.is_file() {
        return Err(ImportError::Contract(format!("{}: not a regular file", path.display())));
    }
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => {
            Err(ImportError::Contract(format!("{}: import writer busy", path.display())))
        }
        Err(fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

/// Converts the opened game `game` into `<content>/base`, replacing a previous base only once the new one is complete.
/// `content` must not be (or lie under) the folder the game was opened from: the original is never written.
pub fn import_game(game: &GameSource, content: &Path) -> Result<ImportOutcome> {
    if is_within(content, game.path())? {
        return Err(ImportError::Contract(format!(
            "content directory {} is inside the original game directory {}",
            content.display(),
            game.path().display()
        )));
    }
    std::fs::create_dir_all(content)?;
    import_transaction(content, |tmp| build(game, tmp))
}

fn import_transaction(content: &Path, build: impl FnOnce(&Path) -> Result<ContentManifest>) -> Result<ImportOutcome> {
    let _lock = import_lock(content)?;
    let mut warnings = Vec::new();
    remove_stale(content, &mut warnings)?;
    let tmp = content.join(format!("base.tmp-{}", std::process::id()));
    let result = build(&tmp).and_then(|manifest| {
        let old = content.join(format!("base.old-{}", std::process::id()));
        let leftover = replace_dir(&tmp, &content.join("base"), &old)?;
        warnings.extend(leftover.leftover_backup.map(|e| {
            format!("new base installed, but the previous one could not be removed from {}: {e}", old.display())
        }));
        Ok(manifest)
    });
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    result.map(|manifest| ImportOutcome { manifest, warnings })
}

fn build(game: &GameSource, out: &Path) -> Result<ContentManifest> {
    let mut writer = ContentWriter::new(out)?;
    let mut source = Vec::new();

    let files: Vec<&str> = PACKS.iter().map(|p| p.file).collect();
    let loaded = par_map(&files, |file| -> Result<(SourceFile, DecodedPack)> {
        let (hash, bytes) = read_hashed(game, file)?;
        let pack = DecodedPack::from_encoded(file, bytes).map_err(core_err)?;
        Ok((hash, pack))
    });
    let mut decoded = Vec::with_capacity(files.len());
    for result in loaded {
        let (hash, pack) = result?;
        source.push(hash);
        decoded.push(pack);
    }
    let packs = SourcePacks { packs: decoded };

    // Textures: names must be unique across packs.
    let textures: Vec<(&str, &str)> = texture_members().collect();
    let mut seen: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (file, name) in &textures {
        seen.entry(name.to_ascii_lowercase()).or_default().push(format!("{file}/{name}"));
    }
    fail_duplicates("texture", seen)?;
    let known: BTreeSet<&'static str> = textures.iter().map(|(_, n)| *n).collect();
    let encoded = par_map(&textures, |(file, name)| -> Result<Vec<u8>> {
        let tga = packs.member(file, name).map_err(core_err)?;
        let pixels = decode_tga(tga).map_err(|e| ImportError::Format(format!("{file}/{name}: {e}")))?;
        let has_alpha = tga.get(TGA_PIXEL_DEPTH_AT) == Some(&TGA_ALPHA_DEPTH);
        let bytes = encode_texture(&pixels, has_alpha)?;
        // The renderer decodes the pixels at the first draw, so a texture that does not decode is refused here (the
        // whole chain, as the renderer reads it), not when the game first draws.
        decode_ktx2_rgba(&bytes)
            .map_err(|e| ImportError::Format(format!("{file}/{name}: the encoded texture does not decode: {e}")))?;
        Ok(bytes)
    });
    for ((_, name), bytes) in textures.iter().zip(encoded) {
        writer.put(&format!("textures/{name}"), "ktx2", &bytes?)?;
    }
    let [card_width, card_height] = CARD_SIZE;
    let blank = [255, 255, 255, 0].repeat((card_width * card_height) as usize);
    writer.put(
        &format!("textures/{CARD_TEXTURE}"),
        "ktx2",
        &encode_lossless_rgba_no_mips(card_width, card_height, &blank)?,
    )?;
    let glyphs = price_atlas(|name| {
        let file = textures.iter().find(|(_, member)| *member == name).map(|(file, _)| *file);
        let file = file.ok_or_else(|| ImportError::Contract(format!("no texture pack holds {name}")))?;
        decode_tga(packs.member(file, name).map_err(core_err)?)
            .map_err(|e| ImportError::Format(format!("{file}/{name}: {e}")))
    })?;
    writer.put(&format!("textures/{PRICE_GLYPHS_TEXTURE}"), "ktx2", &glyphs)?;

    // Models.
    let logical = texture_logical(&known);
    let osaka_bytes = packs.model("OSAKA").map_err(core_err)?.2;
    let osaka =
        parse_hgm_with_texture_imports(osaka_bytes, &[]).map_err(|e| ImportError::Format(format!("OSAKA: {e}")))?;
    let imports: Vec<&str> = osaka.textures.iter().map(|t| t.name).collect();
    let mut osaka = Some(osaka);
    let mut owners: HashMap<String, [f32; TRANSFORM_SCALARS]> = HashMap::new();
    let mut models: Vec<(&str, Hgm<'_>)> = Vec::new();
    for name in model_names() {
        let hgm = if name == "OSAKA" {
            osaka.take().ok_or_else(|| ImportError::Contract("duplicate OSAKA model".into()))?
        } else {
            let bytes = packs.model(name).map_err(core_err)?.2;
            parse_hgm_with_texture_imports(bytes, &imports).map_err(|e| ImportError::Format(format!("{name}: {e}")))?
        };
        for t in &hgm.transforms {
            owners.entry(t.name.to_string()).or_insert(t.scalars); // first catalog model wins
        }
        models.push((name, hgm));
    }
    let glbs = par_map(&models, |(name, hgm)| model_to_glb(name, hgm, &logical));
    for ((name, _), glb) in models.iter().zip(glbs) {
        writer.put(&format!("models/{name}"), "glb", &glb?)?;
    }

    // Animation groups: names must be unique across members.
    let mut hgas = Vec::new();
    let mut seen: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for pack in PACKS.iter().filter(|p| p.file.starts_with("animation/")) {
        for entry in pack.entries {
            let bytes = packs.member(pack.file, entry.name).map_err(core_err)?;
            let hga =
                parse_hga(bytes).map_err(|e| ImportError::Format(format!("{}/{}: {e}", pack.file, entry.name)))?;
            for g in &hga.groups {
                seen.entry(g.name.to_ascii_lowercase()).or_default().push(format!("{}/{}", pack.file, entry.name));
            }
            hgas.push(hga);
        }
    }
    fail_duplicates("animation group", seen)?;
    let rest = |name: &str| owners.get(name).copied();
    let groups: Vec<(&crate::original::hga::Hga<'_>, &str)> =
        hgas.iter().flat_map(|h| h.groups.iter().map(move |g| (h, g.name))).collect();
    let glbs = par_map(&groups, |(hga, group)| group_to_glb(hga, group, &rest));
    for ((_, group), glb) in groups.iter().zip(glbs) {
        writer.put(&format!("anims/{group}"), "glb", &glb?)?;
    }

    // Sounds.
    let mut members = Vec::new();
    for pack in [&SOUND00, &SOUND01] {
        let (hash, bytes) = read_hashed(game, pack.file)?;
        source.push(hash);
        members.extend(crate::source::members_from_pack(pack, bytes).map_err(core_err)?);
    }
    let opus = par_map(&members, encode_opus);
    for (m, bytes) in members.iter().zip(opus) {
        writer.put(&format!("sounds/{}", m.name), "opus", &bytes?)?;
    }

    // UI.
    let exe = game.read("tsu_han.exe")?;
    let clipper = game.read("clipper/clipper00.bin")?;
    source.push(SourceFile { path: "tsu_han.exe".into(), blake3: blake3::hash(&exe).to_hex().to_string() });
    source
        .push(SourceFile { path: "clipper/clipper00.bin".into(), blake3: blake3::hash(&clipper).to_hex().to_string() });
    let cursors = import_ui(&exe, &clipper, &mut writer)?;

    source.sort_by(|a, b| a.path.cmp(&b.path));
    writer.finish(source, cursors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_testkit::Scratch;
    use std::sync::mpsc;

    #[test]
    fn concurrent_import_preserves_stage_and_publishes_complete_base() {
        let scratch = Scratch::new("concurrent-import");
        let content = scratch.join("content");
        let game_dir = scratch.join("game");
        fs::create_dir_all(&content).unwrap();
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(game_dir.join("tsu_han.exe"), b"synthetic").unwrap();
        let game = GameSource::open(&game_dir).unwrap();
        fs::create_dir(content.join("base")).unwrap();
        fs::write(content.join("base/old"), b"old").unwrap();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        std::thread::scope(|scope| {
            let worker_content = &content;
            let worker = scope.spawn(move || {
                import_transaction(worker_content, |stage| {
                    let mut writer = ContentWriter::new(stage)?;
                    writer.put("first", "bin", b"first")?;
                    ready_tx.send(()).unwrap();
                    resume_rx.recv().unwrap();
                    writer.put("second", "bin", b"second")?;
                    writer.finish(Vec::new(), Vec::new())
                })
            });
            ready_rx.recv().unwrap();
            let competing = import_game(&game, &content);
            let old = fs::read(content.join("base/old"));
            resume_tx.send(()).unwrap();
            assert!(matches!(competing, Err(ImportError::Contract(message)) if message.contains("import writer busy")));
            assert_eq!(old.unwrap(), b"old");
            let outcome = worker.join().unwrap().unwrap();
            assert_eq!(outcome.manifest.resources.len(), 2);
            assert_eq!(fs::read(content.join("base/first.bin")).unwrap(), b"first");
            assert_eq!(fs::read(content.join("base/second.bin")).unwrap(), b"second");
            assert!(!content.join("base/old").exists());
        });
        assert!(import_game(&game, &content).is_err());
        assert_eq!(fs::read(content.join("base/first.bin")).unwrap(), b"first");
        assert_eq!(fs::read(content.join("base/second.bin")).unwrap(), b"second");
    }
}
