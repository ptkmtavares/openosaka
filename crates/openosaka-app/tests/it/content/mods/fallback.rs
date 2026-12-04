//! The startup fallback: a layer that passed `mod build` and still breaks the world is reported, the game retries once
//! with the base content, and a failing base content is the result.
use super::{Env, base_bytes, base_content, headless, mod_toml, rename_node_glb, spec, write_files};
use openosaka_content::{BuildRecord, Origin, SourceHash, hash_file};
use openosaka_import::{ContentWriter, SourceFile};
use openosaka_runtime::{CameraPointer, ProfileError, WorldError, persistence::StoreError, with_world};
use std::path::Path;

/// Installs a mod the way `mod build` would leave it (`mods/<id>` source, `mods/.built/<id>` layer, `order.txt`)
/// without running any validation: `files` are `(logical, ext, bytes)`. Models a mod that passed `mod build` under an
/// older or laxer rule, or whose breakage only shows when the world is assembled.
fn install_unchecked(env: &Env, id: &str, files: &[(&str, &str, Vec<u8>)]) {
    let source = env.mods().join(id);
    std::fs::create_dir_all(&source).expect("create source");
    std::fs::write(source.join("mod.toml"), mod_toml(id)).expect("write mod.toml");
    let mut hashes =
        vec![SourceHash { path: "mod.toml".to_owned(), blake3: hash_file(&source.join("mod.toml")).expect("hash") }];
    let built = env.mods().join(".built").join(id);
    let mut writer = ContentWriter::new(&built).expect("layer writer");
    for (logical, ext, bytes) in files {
        let file = source.join(format!("{logical}.{ext}"));
        write_files(&source, &[(&format!("{logical}.{ext}"), bytes)]);
        hashes.push(SourceHash { path: format!("{logical}.{ext}"), blake3: hash_file(&file).expect("hash") });
        writer.put(logical, ext, bytes).expect("put resource");
    }
    let listed =
        hashes.iter().map(|hash| SourceFile { path: hash.path.clone(), blake3: hash.blake3.clone() }).collect();
    writer.finish(listed, Vec::new()).expect("content.toml");
    std::fs::write(built.join("mod.toml"), mod_toml(id)).expect("write built mod.toml");
    BuildRecord { api: 1, importer: "0.1.0".to_owned(), sources: hashes }.write(&built).expect("build.toml");
    let order = env.mods().join("order.txt");
    let mut text = std::fs::read_to_string(&order).unwrap_or_default();
    text.push_str(id);
    text.push('\n');
    std::fs::write(order, text).expect("write order.txt");
}

/// A mod can pass `mod build` and still break the world: here a garment whose joint OSAKA does not have, written
/// past the validator (a rule that did not exist yet, or a later mod replacing OSAKA under an older garment). The
/// game must not stay down: it reports the layers, retries once with the base content and runs.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn startup_falls_back_to_base_when_a_mod_breaks_the_scene() {
    let env = Env::new("fallback");
    let broken = rename_node_glb(&base_bytes("models/CLOTH.glb"), "spine1", "spineMissing");
    install_unchecked(&env, "bone-typo", &[("models/CLOTH", "glb", broken)]);
    let store = env.store();
    assert_eq!(store.mods().len(), 1, "the layer is applied: {:?}", store.warnings());
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    assert_eq!(store.origin("models/CLOTH"), Some(Origin::Mod("bone-typo")));

    let pointer = CameraPointer::default();
    let steps = with_world::<_, WorldError>(spec(&store, &pointer), |input| {
        assert!(input.content.mods().is_empty(), "the world runs on the base content only");
        assert_eq!(input.content.origin("models/CLOTH"), Some(Origin::Base));
        let warning = input.fallback.as_deref().expect("a fallback warning");
        assert!(warning.contains("bone-typo") && warning.contains("spineMissing"), "{warning}");
        let mut world = input.build()?;
        headless(&mut world, 60)?;
        Ok(world.sim.updates())
    })
    .expect("the game starts with the base content");
    assert_eq!(steps, 60);

    // Without a broken mod there is no fallback and nothing changes.
    let clean = Env::new("fallback-clean");
    let store = clean.store();
    with_world::<_, WorldError>(spec(&store, &pointer), |input| {
        assert!(input.fallback.is_none());
        Ok(())
    })
    .expect("base content starts");
}

/// The layer also loads fine here: only assembling the simulation fails (a clip whose file holds another group), so
/// the trial world, not the content load, is what notices.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn startup_falls_back_when_only_the_trial_world_fails() {
    let env = Env::new("fallback-trial");
    install_unchecked(&env, "wrong-clip", &[("anims/osakaWalk04", "glb", base_bytes("anims/osakaFuro01.glb"))]);
    let store = env.store();
    assert_eq!(store.origin("anims/osakaWalk04"), Some(Origin::Mod("wrong-clip")));

    let pointer = CameraPointer::default();
    with_world::<_, WorldError>(spec(&store, &pointer), |input| {
        let warning = input.fallback.as_deref().expect("a fallback warning");
        assert!(warning.contains("wrong-clip"), "{warning}");
        assert!(input.content.mods().is_empty());
        let mut world = input.build()?;
        headless(&mut world, 30)
    })
    .expect("the game starts with the base content");

    // With a profile: the failed attempt had locked it, and the retry must be able to lock it again (and the mods
    // directory stays out of the profile's reach, also on the base content).
    let profile = openosaka_config::Persistence::new(env.root.join("profile"), openosaka_config::SaveName::default());
    let mut with_profile = spec(&store, &pointer);
    with_profile.persistence = Some(profile.clone());
    with_world::<_, WorldError>(with_profile, |input| {
        assert!(input.fallback.is_some() && input.store.is_some());
        let mut world = input.build()?;
        headless(&mut world, 30)
    })
    .expect("the retry locks the profile the failed attempt released");

    let mut inside_mods = spec(&store, &pointer);
    inside_mods.persistence =
        Some(openosaka_config::Persistence::new(env.mods().join("profile"), openosaka_config::SaveName::default()));
    let error = with_world::<_, WorldError>(inside_mods, |_| Ok(())).expect_err("a profile under mods/ is refused");
    assert!(matches!(error, WorldError::Profile(ProfileError::Store(StoreError::UnsafePath { .. }))), "{error}");
}

/// When the base content cannot build the world either, that error is the result (no loop, no third attempt).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn startup_returns_the_base_error_when_the_retry_fails_too() {
    let env = Env::new("fallback-fails");
    // A base whose CLOTH garment file is missing: only the mod's CLOTH makes the first attempt reach it.
    let base = env.content().join("base");
    std::fs::remove_file(&base).expect("unlink base link");
    link_tree(&base_content().join("base"), &base, &["models/CLOTH.glb"]);
    let broken = rename_node_glb(&base_bytes("models/CLOTH.glb"), "spine1", "spineMissing");
    install_unchecked(&env, "bone-typo", &[("models/CLOTH", "glb", broken)]);
    let store = env.store();
    assert_eq!(store.mods().len(), 1);

    let pointer = CameraPointer::default();
    let error = with_world::<_, WorldError>(spec(&store, &pointer), |_| Ok(())).expect_err("both attempts fail");
    let message = error.to_string();
    assert!(message.contains("CLOTH"), "{message}");
    assert!(!message.contains("spineMissing"), "the base error, not the mod's: {message}");
}

/// `dest` mirrors `source` with symbolic links to the files, except those in `omit` (paths relative to `source`).
fn link_tree(source: &Path, dest: &Path, omit: &[&str]) {
    fn walk(source: &Path, dest: &Path, rel: &str, omit: &[&str]) {
        std::fs::create_dir_all(dest).expect("create dir");
        for entry in std::fs::read_dir(source).expect("read dir") {
            let entry = entry.expect("entry");
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if omit.contains(&rel.as_str()) {
                continue;
            }
            if entry.path().is_dir() {
                walk(&entry.path(), &dest.join(&name), &rel, omit);
            } else {
                #[cfg(unix)]
                std::os::unix::fs::symlink(entry.path(), dest.join(&name)).expect("link file");
                #[cfg(windows)]
                std::os::windows::fs::symlink_file(entry.path(), dest.join(&name)).expect("link file");
            }
        }
    }
    walk(source, dest, "", omit);
}
