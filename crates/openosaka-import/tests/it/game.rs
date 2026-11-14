use crate::common::pristine;
use openosaka_import::source::catalog::PACKS;
use openosaka_import::source::sound_catalog::{SOUND00, SOUND01};
use openosaka_import::{ContentManifest, import_game, model_names};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("openosaka-import-game-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn files_of(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).expect("read_dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path.strip_prefix(root).expect("prefix").to_string_lossy().into_owned();
                out.insert(rel, std::fs::read(&path).expect("read"));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// One full import shared by the read-only assertions.
fn imported() -> &'static (PathBuf, ContentManifest) {
    static ONCE: std::sync::OnceLock<(PathBuf, ContentManifest)> = std::sync::OnceLock::new();
    ONCE.get_or_init(|| {
        let content = scratch("full");
        let manifest = import_game(&pristine(), &content).expect("import").manifest;
        (content.join("base"), manifest)
    })
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn import_is_deterministic() {
    let (base, _) = imported();
    let other = scratch("again");
    import_game(&pristine(), &other).expect("second import");
    let (a, b) = (files_of(base), files_of(&other.join("base")));
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    for (name, bytes) in &a {
        assert!(bytes == &b[name], "{name} differs between imports");
    }
    assert!(a.contains_key("content.toml"));
    let _ = std::fs::remove_dir_all(other);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn import_lists_every_catalog_resource() {
    let (_, manifest) = imported();
    let mut expected: Vec<String> = Vec::new();
    expected.extend(model_names().into_iter().map(|n| format!("models/{n}")));
    for p in PACKS.iter().filter(|p| p.file.starts_with("model/texture")) {
        expected.extend(p.entries.iter().map(|e| format!("textures/{}", e.name)));
    }
    // Animation groups are named inside the members; every one must be listed, and nothing else under anims/.
    let anims = manifest.resources.iter().filter(|r| r.logical.starts_with("anims/")).count();
    assert!(anims > 0);
    for s in SOUND00.spans.iter().chain(SOUND01.spans) {
        expected.push(format!("sounds/{}", s.name));
    }
    expected.extend(
        [
            "ui/splash",
            "ui/cursor_move",
            "ui/cursor_rotate",
            "ui/cursor_pay",
            "ui/clip_640",
            "ui/clip_800",
            "ui/clip_1200",
        ]
        .map(String::from),
    );
    for name in &expected {
        let n = manifest.resources.iter().filter(|r| &r.logical == name).count();
        assert_eq!(n, 1, "{name} listed {n} times");
    }
    let mut all: Vec<&str> = manifest.resources.iter().map(|r| r.logical.as_str()).collect();
    let total = all.len();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), total, "logical names unique");
    assert_eq!(total, expected.len() + anims);
    assert_eq!(manifest.cursors.len(), 3);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn failed_import_keeps_previous_base() {
    let game = scratch("trunc-game");
    std::fs::create_dir_all(&game).unwrap();
    // Symlink every original file except one pack, which is a truncated copy; the original is only read.
    fn mirror(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.path().is_dir() {
                mirror(&entry.path(), &target);
            } else if entry.path().ends_with("model/model03.bin") {
                let bytes = std::fs::read(entry.path()).unwrap();
                std::fs::write(&target, &bytes[..bytes.len() / 2]).unwrap();
            } else {
                #[cfg(unix)]
                std::os::unix::fs::symlink(entry.path(), &target).unwrap();
                #[cfg(windows)]
                std::os::windows::fs::symlink_file(entry.path(), &target).unwrap();
            }
        }
    }
    mirror(&pristine(), &game);
    let content = scratch("keep");
    std::fs::create_dir_all(content.join("base")).unwrap();
    std::fs::write(content.join("base/marker"), b"previous").unwrap();
    // Leftovers of a killed earlier import (other pids) are cleaned up even when this import fails.
    std::fs::create_dir_all(content.join("base.tmp-1")).unwrap();
    std::fs::create_dir_all(content.join("base.old-2")).unwrap();
    assert!(import_game(&game, &content).is_err());
    assert_eq!(std::fs::read(content.join("base/marker")).unwrap(), b"previous");
    let leftovers: Vec<_> =
        std::fs::read_dir(&content).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(leftovers, ["base"], "no base.tmp-*/base.old-* left");
    let _ = std::fs::remove_dir_all(game);
    let _ = std::fs::remove_dir_all(content);
}

#[test]
fn import_rejects_content_inside_the_game_directory() {
    let game = scratch("guard-game");
    std::fs::create_dir_all(&game).unwrap();
    for content in [game.clone(), game.join("content"), game.join("a/b/c")] {
        let err = import_game(&game, &content).err().expect("must be rejected");
        assert!(matches!(err, openosaka_import::ImportError::Contract(_)), "{err}");
    }
    // Nothing was created inside the (fake) original.
    assert_eq!(std::fs::read_dir(&game).unwrap().count(), 0);
    #[cfg(unix)]
    {
        let link = scratch("guard-link");
        std::os::unix::fs::symlink(&game, &link).unwrap();
        assert!(import_game(&game, &link.join("content")).is_err());
        assert_eq!(std::fs::read_dir(&game).unwrap().count(), 0);
        let _ = std::fs::remove_file(link);
    }
    let _ = std::fs::remove_dir_all(game);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn stale_leftovers_are_removed_before_a_successful_import() {
    let content = scratch("stale");
    std::fs::create_dir_all(content.join("base.tmp-1/x")).unwrap();
    std::fs::create_dir_all(content.join("base.old-2")).unwrap();
    std::fs::create_dir_all(content.join("keepme")).unwrap();
    let outcome = import_game(&pristine(), &content).expect("import");
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);
    let mut names: Vec<_> =
        std::fs::read_dir(&content).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["base", "keepme"]);
    let _ = std::fs::remove_dir_all(content);
}
