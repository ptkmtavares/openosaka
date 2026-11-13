//! Whole-game import: reads every pack the catalog names, converts it and publishes `<content>/base` atomically.

use crate::source::catalog::PACKS;
use crate::source::sound_catalog::{SOUND00, SOUND01};
use crate::source::{DecodedPack, SourcePacks};
use crate::{
    ContentManifest, ContentWriter, ImportError, Result, SourceFile, encode_opus, encode_texture, group_to_glb,
    import_ui, model_to_glb,
};
use openosaka_content::texture::decode_ktx2_rgba;
use openosaka_formats::hga::parse_hga;
use openosaka_formats::hgm::{Hgm, parse_hgm_with_texture_imports};
use openosaka_formats::tga::decode_tga;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};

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

/// Worker threads of [`par_map`] (our choice).
const PAR_THREADS: usize = 6;
/// Header byte holding the pixel depth of a TGA image (Truevision TGA header, offset 16).
const TGA_PIXEL_DEPTH_AT: usize = 16;
/// Pixel depth of a TGA with an alpha channel (32 bits: BGRA).
const TGA_ALPHA_DEPTH: u8 = 32;
/// Floats per transform record: the nine scalars read into `Transform::scalars` by `openosaka-formats`.
const TRANSFORM_SCALARS: usize = 9;
/// Runs `f` over `items` on up to 6 threads; results come back in input order, so output is deterministic.
fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let chunk = items.len().div_ceil(PAR_THREADS).max(1);
    std::thread::scope(|s| {
        let f = &f;
        let handles: Vec<_> =
            items.chunks(chunk).map(|c| s.spawn(move || c.iter().map(f).collect::<Vec<_>>())).collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p))).collect()
    })
}

/// Reads `game/rel` once; the returned hash describes exactly the returned bytes.
fn read_hashed(game: &Path, rel: &str) -> Result<(SourceFile, Vec<u8>)> {
    let bytes = std::fs::read(game.join(rel))
        .map_err(|e| ImportError::Io(std::io::Error::new(e.kind(), format!("{rel}: {e}"))))?;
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

/// Converts the game in `game` into `<content>/base`, replacing a previous base only once the new one is complete.
/// `content` must not be (or lie under) `game`: the original directory is never written.
pub fn import_game(game: &Path, content: &Path) -> Result<ImportOutcome> {
    if is_within(content, game)? {
        return Err(ImportError::Contract(format!(
            "content directory {} is inside the original game directory {}",
            content.display(),
            game.display()
        )));
    }
    std::fs::create_dir_all(content)?;
    let mut warnings = Vec::new();
    remove_stale(content, &mut warnings)?;
    let tmp = content.join(format!("base.tmp-{}", std::process::id()));
    let result = build(game, &tmp).and_then(|manifest| {
        swap_base(content, &tmp, &|a, b| std::fs::rename(a, b)).map(|warning| {
            warnings.extend(warning);
            manifest
        })
    });
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    result.map(|manifest| ImportOutcome { manifest, warnings })
}

/// Publishes `tmp` as `<content>/base`. The old base is moved aside first and restored if the second rename fails.
/// Returns a warning when the new base is in place but the old one could not be removed.
pub(crate) fn swap_base(
    content: &Path,
    tmp: &Path,
    rename: &dyn Fn(&Path, &Path) -> std::io::Result<()>,
) -> Result<Option<String>> {
    let base = content.join("base");
    let old = content.join(format!("base.old-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&old);
    let had_old = base.exists();
    if had_old {
        rename(&base, &old)?;
    }
    if let Err(e) = rename(tmp, &base) {
        if had_old {
            std::fs::rename(&old, &base).map_err(|restore| {
                ImportError::Contract(format!(
                    "install failed ({e}) and restoring the previous base failed ({restore})"
                ))
            })?;
        }
        return Err(e.into());
    }
    let removed = if had_old { std::fs::remove_dir_all(&old) } else { Ok(()) };
    Ok(removed
        .err()
        .map(|e| format!("new base installed, but the previous one could not be removed from {}: {e}", old.display())))
}

fn build(game: &Path, out: &Path) -> Result<ContentManifest> {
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
        let pixels = decode_tga(tga).map_err(|e| ImportError::Format(format!("{file}/{name}: {e:?}")))?;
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

    // Models.
    let logical = texture_logical(&known);
    let osaka_bytes = packs.model("OSAKA").map_err(core_err)?.2;
    let osaka =
        parse_hgm_with_texture_imports(osaka_bytes, &[]).map_err(|e| ImportError::Format(format!("OSAKA: {e:?}")))?;
    let imports: Vec<&str> = osaka.textures.iter().map(|t| t.name).collect();
    let mut owners: HashMap<String, [f32; TRANSFORM_SCALARS]> = HashMap::new();
    let mut models: Vec<(&str, Hgm<'_>)> = Vec::new();
    for name in model_names() {
        let bytes = packs.model(name).map_err(core_err)?.2;
        let hgm = parse_hgm_with_texture_imports(bytes, &imports)
            .map_err(|e| ImportError::Format(format!("{name}: {e:?}")))?;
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
                parse_hga(bytes).map_err(|e| ImportError::Format(format!("{}/{}: {e:?}", pack.file, entry.name)))?;
            for g in &hga.groups {
                seen.entry(g.name.to_ascii_lowercase()).or_default().push(format!("{}/{}", pack.file, entry.name));
            }
            hgas.push(hga);
        }
    }
    fail_duplicates("animation group", seen)?;
    let rest = |name: &str| owners.get(name).copied();
    let groups: Vec<(&openosaka_formats::hga::Hga<'_>, &str)> =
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
    let exe = std::fs::read(game.join("tsu_han.exe"))?;
    let clipper = std::fs::read(game.join("clipper/clipper00.bin"))?;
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

    #[test]
    fn failed_install_restores_previous_base() {
        let dir = std::env::temp_dir().join(format!("openosaka-swap-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("base")).unwrap();
        std::fs::write(dir.join("base/marker"), b"old").unwrap();
        let tmp = dir.join("tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("marker"), b"new").unwrap();
        // Let the first rename (base -> base.old) through; fail the second (tmp -> base).
        let rename = |from: &Path, to: &Path| {
            if from.ends_with("tmp") { Err(std::io::Error::other("forced")) } else { std::fs::rename(from, to) }
        };
        assert!(swap_base(&dir, &tmp, &rename).is_err());
        assert_eq!(std::fs::read(dir.join("base/marker")).unwrap(), b"old");
        assert!(tmp.exists());
        assert!(!dir.join(format!("base.old-{}", std::process::id())).exists());
        assert_eq!(swap_base(&dir, &tmp, &|a, b| std::fs::rename(a, b)).unwrap(), None);
        assert_eq!(std::fs::read(dir.join("base/marker")).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
