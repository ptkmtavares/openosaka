//! The startup fallback: a layer that passed `mod build` and still breaks the world is reported, the game retries once
//! with the base content, and a failing base content is the result.
use super::{Env, base_bytes, base_content, headless, join_glb, rename_node_glb, spec, split_glb};
use openosaka_content::Origin;
use openosaka_runtime::{CameraPointer, ProfileError, WorldError, persistence::StoreError, with_world};
use std::path::Path;

/// A freshly built actor replacement can invalidate a garment supplied by the base layer.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn startup_falls_back_when_a_built_actor_breaks_a_base_garment() {
    let env = Env::new("fallback-built-actor");
    let actor = rename_node_glb(&base_bytes("models/OSAKA.glb"), "spine1", "spineMissing");
    env.install(&super::Example { id: "bone-typo", files: vec![("models/OSAKA.glb".into(), actor)] });
    let store = env.store();
    assert_eq!(store.mods().len(), 1, "the layer is applied: {:?}", store.warnings());
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    assert_eq!(store.origin("models/OSAKA"), Some(Origin::Mod("bone-typo")));

    let pointer = CameraPointer::default();
    let steps = with_world::<_, WorldError>(spec(&store, &pointer), |input| {
        assert!(input.content.mods().is_empty(), "the game retries with the base content");
        assert_eq!(input.content.origin("models/OSAKA"), Some(Origin::Base));
        let warning = input.fallback.as_deref().expect("a fallback warning");
        assert!(warning.contains("bone-typo") && warning.contains("spine1"), "{warning}");
        let mut world = input.build()?;
        headless(&mut world, 60)?;
        Ok(world.sim.updates())
    })
    .expect("the base content starts after the modded world fails");
    assert_eq!(steps, 60);
    drop(store);
    drop(env);

    let clean = Env::new("fallback-clean");
    let store = clean.store();
    with_world::<_, WorldError>(spec(&store, &pointer), |input| {
        assert!(input.fallback.is_none());
        Ok(())
    })
    .expect("base content starts");
}

/// A freshly built clip with inconsistent track periods fails only when the trial simulation assembles.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn startup_falls_back_when_only_the_trial_world_fails() {
    let env = Env::new("fallback-trial");
    let (json, mut bin) = split_glb(&base_bytes("anims/osakaWalk04.glb"));
    let tracks = json["extensions"]["OPENOSAKA_scalar_tracks"]["tracks"].as_array().unwrap();
    assert!(tracks.len() > 1);
    let accessor = usize::try_from(tracks[0]["segments"].as_u64().unwrap()).unwrap();
    let view = usize::try_from(json["accessors"][accessor]["bufferView"].as_u64().unwrap()).unwrap();
    let offset = usize::try_from(
        json["bufferViews"][view]["byteOffset"].as_u64().unwrap_or(0)
            + json["accessors"][accessor]["byteOffset"].as_u64().unwrap_or(0),
    )
    .unwrap();
    let duration = f32::from_le_bytes(bin[offset..offset + 4].try_into().unwrap());
    bin[offset..offset + 4].copy_from_slice(&(duration + 1.0).to_le_bytes());
    env.install(&super::Example {
        id: "wrong-clip",
        files: vec![("anims/osakaWalk04.glb".into(), join_glb(&json, &bin))],
    });
    let store = env.store();
    assert_eq!(store.origin("anims/osakaWalk04"), Some(Origin::Mod("wrong-clip")));

    let pointer = CameraPointer::default();
    with_world::<_, WorldError>(spec(&store, &pointer), |input| {
        let warning = input.fallback.as_deref().expect("a fallback warning");
        assert!(
            warning.contains("wrong-clip") && warning.contains("osakaWalk04 has no consistent period"),
            "{warning}"
        );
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
    let garment = base_bytes("models/CLOTH.glb");
    env.install(&super::Example { id: "garment", files: vec![("models/CLOTH.glb".into(), garment)] });
    let actor = rename_node_glb(&base_bytes("models/OSAKA.glb"), "spine1", "spineMissing");
    env.install(&super::Example { id: "bone-typo", files: vec![("models/OSAKA.glb".into(), actor)] });

    // Only the built mod supplies CLOTH; the base retry must report the missing base garment.
    let base = env.content().join("base");
    std::fs::remove_file(&base).expect("unlink base link");
    link_tree(&base_content().join("base"), &base, &["models/CLOTH.glb"]);
    let store = env.store();
    assert_eq!(store.mods().len(), 2, "{:?}", store.warnings());
    assert_eq!(store.origin("models/CLOTH"), Some(Origin::Mod("garment")));
    assert_eq!(store.origin("models/OSAKA"), Some(Origin::Mod("bone-typo")));

    let pointer = CameraPointer::default();
    let error = with_world::<_, WorldError>(spec(&store, &pointer), |_| Ok(())).expect_err("both attempts fail");
    let message = error.to_string();
    assert!(message.contains("CLOTH"), "{message}");
    assert!(!message.contains("spine1"), "the base error, not the mod's: {message}");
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
                std::os::unix::fs::symlink(entry.path(), dest.join(&name)).expect("link file");
            }
        }
    }
    walk(source, dest, "", omit);
}
