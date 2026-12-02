//! `GameSource`: the original game as a folder or a `.zip`, found by where `tsu_han.exe` is.

use std::io::Write;
use std::path::Path;

use openosaka_import::{GameSource, ImportError};
use openosaka_testkit::Scratch;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

/// Writes a zip holding `(entry name, bytes)` pairs and returns its path.
fn zip_of(dir: &Scratch, name: &str, entries: &[(&str, &[u8])]) -> std::path::PathBuf {
    let path = dir.join(name);
    let mut zip = ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (entry, bytes) in entries {
        zip.start_file(*entry, SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    path
}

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
fn a_folder_without_the_executable_is_not_the_game() {
    let scratch = Scratch::new("game-source-not-game");
    folder_of(&scratch.join("game"), &[("readme.txt", b"hello")]);
    let error = GameSource::open(&scratch.join("game")).unwrap_err();
    assert!(matches!(error, ImportError::NotTheGame(_)), "{error}");
}

#[test]
fn a_zip_opens_whatever_folder_it_keeps_the_game_in() {
    // (entry prefix, case of the executable's name)
    const CASES: &[(&str, &str)] = &[("", "tsu_han.exe"), ("Osaka/", "TSU_HAN.EXE"), ("a\\b/", "tsu_han.exe")];
    for (index, (prefix, exe)) in CASES.iter().enumerate() {
        let scratch = Scratch::new(&format!("game-source-zip-{index}"));
        let path = zip_of(
            &scratch,
            "game.zip",
            &[
                ("junk/tsu_han.exe.bak", b"no"),
                (&format!("{prefix}{exe}"), b"exe"),
                (&format!("{prefix}Sound/S.bin"), b"snd"),
            ],
        );
        let source = GameSource::open(&path).unwrap_or_else(|error| panic!("{prefix:?}: {error}"));
        assert_eq!(source.read("tsu_han.exe").unwrap(), b"exe", "{prefix:?}");
        assert_eq!(source.read("sound/s.bin").unwrap(), b"snd", "{prefix:?}: names are not case sensitive");
    }
}

#[test]
fn a_missing_member_is_none_and_an_oversize_one_is_refused() {
    let scratch = Scratch::new("game-source-members");
    let path = zip_of(&scratch, "game.zip", &[("tsu_han.exe", b"exe"), ("tsu_han.dat", &[7; 64])]);
    let source = GameSource::open(&path).unwrap();
    assert!(source.read_optional("tsu_han.cfg", 1024).unwrap().is_none());
    assert!(source.read("tsu_han.cfg").is_err(), "a required member that is missing is an error");
    assert_eq!(source.read_optional("tsu_han.dat", 64).unwrap().unwrap().len(), 64);
    assert!(source.read_optional("tsu_han.dat", 63).is_err(), "over the bound");
}

#[test]
fn a_zip_without_the_executable_or_a_file_that_is_no_zip_is_refused() {
    let scratch = Scratch::new("game-source-refused");
    let no_exe = zip_of(&scratch, "other.zip", &[("readme.txt", b"hello")]);
    assert!(matches!(GameSource::open(&no_exe).unwrap_err(), ImportError::NotTheGame(_)));
    let text = scratch.join("notes.txt");
    std::fs::write(&text, "not a zip").unwrap();
    assert!(matches!(GameSource::open(&text).unwrap_err(), ImportError::Format(_)));
    assert!(matches!(GameSource::open(&scratch.join("missing")).unwrap_err(), ImportError::Io(_)));
}

#[test]
fn the_shallowest_executable_is_the_root_and_equals_go_by_name() {
    let scratch = Scratch::new("game-source-roots");
    // Zip entries are in no particular order: the shallow root wins, and of two as shallow, the first by name.
    let path = zip_of(
        &scratch,
        "game.zip",
        &[
            ("deep/er/tsu_han.exe", b"deep"),
            ("b/tsu_han.exe", b"b"),
            ("a/tsu_han.exe", b"a"),
            ("a/marker", b"a-marker"),
            ("b/marker", b"b-marker"),
        ],
    );
    assert_eq!(GameSource::open(&path).unwrap().read("marker").unwrap(), b"a-marker");
    let alone = zip_of(&scratch, "alone.zip", &[("x/y/tsu_han.exe", b"y"), ("x/tsu_han.exe", b"x")]);
    assert_eq!(GameSource::open(&alone).unwrap().read("tsu_han.exe").unwrap(), b"x");
}

#[test]
fn folder_and_zip_root_selection_respects_their_search_depths() {
    type Case<'a> = (&'a str, &'a [(&'a str, &'a [u8])], Option<&'a [u8]>, &'a [u8]);
    let cases: &[Case<'_>] = &[
        ("root", &[("tsu_han.exe", b"root"), ("a/tsu_han.exe", b"child")], Some(b"root"), b"root"),
        ("siblings", &[("b/tsu_han.exe", b"b"), ("a/tsu_han.exe", b"a")], Some(b"a"), b"a"),
        ("boundary", &[("a/tsu_han.exe", b"a"), ("a/b/tsu_han.exe", b"deep")], Some(b"a"), b"a"),
        ("deep", &[("a/b/tsu_han.exe", b"deep")], None, b"deep"),
        ("deep-siblings", &[("b/b/tsu_han.exe", b"b"), ("a/b/tsu_han.exe", b"a")], None, b"a"),
    ];
    for (name, entries, folder_expected, zip_expected) in cases {
        let scratch = Scratch::new(&format!("game-source-boundary-{name}"));
        let folder = scratch.join("folder");
        folder_of(&folder, entries);
        let zip = zip_of(&scratch, "game.zip", entries);
        match folder_expected {
            Some(bytes) => {
                assert_eq!(GameSource::open(&folder).unwrap().read("tsu_han.exe").unwrap(), *bytes, "{name}")
            }
            None => assert!(matches!(GameSource::open(&folder), Err(ImportError::NotTheGame(_))), "{name}"),
        }
        assert_eq!(GameSource::open(&zip).unwrap().read("tsu_han.exe").unwrap(), *zip_expected, "{name}");
    }
}

#[test]
fn a_member_of_a_folder_is_bounded_and_may_be_missing() {
    let scratch = Scratch::new("game-source-folder-members");
    let root = scratch.join("game");
    folder_of(&root, &[("tsu_han.exe", b"exe"), ("tsu_han.dat", &[7; 64])]);
    let source = GameSource::open(&root).unwrap();
    assert!(source.read_optional("tsu_han.cfg", 1024).unwrap().is_none());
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
    let zip = zip_of(&scratch, "game.zip", &[("Osaka/tsu_han.exe", b"exe"), ("Osaka/Sound/S.bin", b"snd")]);
    for (what, source) in [("folder", GameSource::open(&root).unwrap()), ("zip", GameSource::open(&zip).unwrap())] {
        assert!(source.contains("tsu_han.exe"), "{what}");
        assert!(!source.contains("tsu_han.cfg"), "{what}");
        assert_eq!(source.contains("tsu_han.dat"), what == "folder", "{what}");
    }
    assert!(GameSource::open(&zip).unwrap().contains("sound/s.bin"), "case does not matter in a zip");
}
