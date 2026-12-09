//! `GameSource`: the original game as a folder, found by where `tsu_han.exe` is.

use std::path::Path;

use openosaka_import::{GameSource, ImportError};
use openosaka_testkit::Scratch;

fn folder_of(dir: &Path, files: &[(&str, &[u8])]) {
    for (rel, bytes) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

#[test]
fn a_folder_opens_at_the_folder_that_holds_the_executable() {
    // (where the files are, what the user picks)
    const CASES: &[(&str, &str)] = &[("", ""), ("original", ""), ("a/original", "a")];
    for (index, (inside, picked)) in CASES.iter().enumerate() {
        let scratch = Scratch::new(&format!("game-source-folder-{index}"));
        let root = scratch.join("game");
        let prefix = if inside.is_empty() { String::new() } else { format!("{inside}/") };
        folder_of(&root, &[(&format!("{prefix}tsu_han.exe"), b"exe"), (&format!("{prefix}sound/s.bin"), b"snd")]);
        let source = GameSource::open(&root.join(picked)).unwrap_or_else(|error| panic!("{inside:?}: {error}"));
        assert_eq!(source.read("sound/s.bin").unwrap(), b"snd", "{inside:?}");
    }
}

#[test]
fn what_is_not_a_folder_with_the_executable_is_refused() {
    let scratch = Scratch::new("game-source-refused");
    folder_of(&scratch.join("no-exe"), &[("readme.txt", b"hello")]);
    // A `.zip` is a file: it has to be unpacked first, whatever it holds.
    folder_of(&scratch, &[("game.zip", b"PK"), ("notes.txt", b"hello")]);
    for name in ["no-exe", "game.zip", "notes.txt"] {
        let error = GameSource::open(&scratch.join(name)).unwrap_err();
        assert!(matches!(error, ImportError::NotTheGame(_)), "{name}: {error}");
    }
    assert!(matches!(GameSource::open(&scratch.join("missing")).unwrap_err(), ImportError::Io(_)));
}

#[test]
fn the_first_subfolder_by_name_is_the_root_and_the_search_goes_one_level_deep() {
    type Case<'a> = (&'a str, &'a [(&'a str, &'a [u8])], Option<&'a [u8]>);
    let cases: &[Case<'_>] = &[
        ("root", &[("tsu_han.exe", b"root"), ("a/tsu_han.exe", b"child")], Some(b"root")),
        ("siblings", &[("b/tsu_han.exe", b"b"), ("a/tsu_han.exe", b"a")], Some(b"a")),
        ("boundary", &[("a/tsu_han.exe", b"a"), ("a/b/tsu_han.exe", b"deep")], Some(b"a")),
        ("deep", &[("a/b/tsu_han.exe", b"deep")], None),
    ];
    for (name, files, expected) in cases {
        let scratch = Scratch::new(&format!("game-source-boundary-{name}"));
        let folder = scratch.join("folder");
        folder_of(&folder, files);
        match expected {
            Some(bytes) => {
                assert_eq!(GameSource::open(&folder).unwrap().read("tsu_han.exe").unwrap(), *bytes, "{name}")
            }
            None => assert!(matches!(GameSource::open(&folder), Err(ImportError::NotTheGame(_))), "{name}"),
        }
    }
}

#[test]
fn a_member_is_bounded_and_may_be_missing() {
    let scratch = Scratch::new("game-source-members");
    let root = scratch.join("game");
    folder_of(&root, &[("tsu_han.exe", b"exe"), ("tsu_han.dat", &[7; 64])]);
    let source = GameSource::open(&root).unwrap();
    assert!(source.read_optional("tsu_han.cfg", 1024).unwrap().is_none());
    assert!(source.read("tsu_han.cfg").is_err(), "a required member that is missing is an error");
    assert_eq!(source.read_optional("tsu_han.dat", 64).unwrap().unwrap().len(), 64);
    assert!(source.read_optional("tsu_han.dat", 63).is_err(), "over the bound");
}

#[test]
fn a_member_is_found_without_being_read() {
    let scratch = Scratch::new("game-source-contains");
    let root = scratch.join("game");
    folder_of(&root, &[("tsu_han.exe", b"exe"), ("Sound/s.bin", b"snd")]);
    // A directory where a file should be still counts: `read` is what reports it.
    std::fs::create_dir_all(root.join("tsu_han.dat")).unwrap();
    let source = GameSource::open(&root).unwrap();
    assert!(source.contains("tsu_han.exe"));
    assert!(!source.contains("tsu_han.cfg"));
    assert!(source.contains("tsu_han.dat"));
}
