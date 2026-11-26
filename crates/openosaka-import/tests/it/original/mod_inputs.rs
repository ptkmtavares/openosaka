//! Mod textures and sounds built against content imported from the original game.
use crate::support::base_content;
use crate::support::mod_inputs::{Img, gradient, ktx2_format, sine, sound, texture, wav};
use crate::support::modpack::{Scratch, base_bytes, error, mod_toml, stored, write_mod};
use openosaka_content::BuildRecord;
use openosaka_content::texture::decode_ktx2_rgba;
use openosaka_import::modpack::{self, ModState};

/// A converter of one input file (`logical` name, file name, bytes) into the bytes the layer holds.
type Convert = fn(&Scratch, &str, &str, &[u8]) -> openosaka_import::Result<Vec<u8>>;

/// A native input: the converter validates the file and copies it unchanged, and refuses the `refused` files.
fn check_native_input(kind: &str, convert: Convert, valid: (&str, &str, &[u8]), refused: &[(&str, &str, &[u8])]) {
    let scratch = Scratch::new(kind);
    let (logical, name, bytes) = valid;
    let copy = convert(&scratch, logical, name, bytes).unwrap_or_else(|e| panic!("{kind}: {logical}: {e}"));
    assert_eq!(copy, bytes, "{kind}: {logical} is copied unchanged");
    for (logical, name, bytes) in refused {
        assert!(convert(&scratch, logical, name, bytes).is_err(), "{kind}: {logical} is refused");
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn native_inputs_are_validated_and_copied() {
    let white = base_bytes("textures/WHITETEX.ktx2");
    let refused: [(&str, &str, &[u8]); 2] = [
        ("textures/bad", "bad.ktx2", b"not a ktx2"),
        // `ui/clip_<n>` must be a mask: an RGBA file is not one.
        ("ui/clip_640", "clip_640.ktx2", &white),
    ];
    check_native_input("ktx2", texture, ("textures/WHITETEX", "WHITETEX.ktx2", &white), &refused);
    let heli = base_bytes("sounds/HELI2.opus");
    check_native_input(
        "opus",
        sound,
        ("sounds/HELI2", "HELI2.opus", &heli),
        &[("sounds/bad", "bad.opus", b"OggS truncated")],
    );
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn png_and_ktx2_same_logical_rejected() {
    let scratch = Scratch::new("same");
    let png = gradient(16, 16, true).png();
    let ktx2 = base_bytes("textures/WHITETEX.ktx2");
    // Another spelling of the same name collides too.
    for (id, png_name) in [("same", "textures/x.png"), ("same-case", "textures/X.PNG")] {
        let message = scratch.refused(id, &[(png_name, &png), ("textures/x.ktx2", &ktx2)]);
        for name in [png_name, "textures/x.ktx2", "same resource"] {
            assert!(message.contains(name), "{id}: {name:?} is not named in {message}");
        }
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn mod_build_converts_every_input_format_and_the_runtime_loads_them() {
    let scratch = Scratch::new("build");
    let alpha = gradient(32, 32, true);
    let opaque = Img::from_fn(64, 64, png::ColorType::Rgb, |x, y| [(x * 4) as u8, (y * 4) as u8, 100]);
    let source = scratch.src("inputs");
    write_mod(
        &source,
        "inputs",
        &[
            ("textures/Skin_Alpha.png", &alpha.png()),
            ("textures/photo.png", &opaque.png()),
            ("textures/sub/deep.png", &alpha.png()),
            ("textures/WHITETEX.ktx2", &base_bytes("textures/WHITETEX.ktx2")),
            ("ui/overlay.png", &alpha.png()),
            ("sounds/beep.wav", &wav(1, 22_050, &sine(22_050, 1, 0.3))),
            ("sounds/tone_stereo.wav", &wav(2, 44_100, &sine(44_100, 2, 0.25))),
            ("sounds/HELI2.opus", &base_bytes("sounds/HELI2.opus")),
        ],
    );
    let report = scratch.add(&source).expect("add");
    assert_eq!(
        report.build.resources,
        [
            "sounds/HELI2",
            "sounds/beep",
            "sounds/tone_stereo",
            "textures/Skin_Alpha",
            "textures/WHITETEX",
            "textures/photo",
            "textures/sub/deep",
            "ui/overlay",
        ]
    );
    let built = scratch.mods().join(".built/inputs");
    assert!(built.join("textures/Skin_Alpha.ktx2").is_file() && built.join("sounds/beep.opus").is_file());
    assert!(!built.join("textures/Skin_Alpha.png").exists(), "only the converted file is in the layer");

    let store = scratch.store();
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    assert_eq!(store.origin("textures/Skin_Alpha"), Some("inputs"));
    // The modder's spelling is kept; the runtime finds it without regard to case.
    assert_eq!(store.load_texture("skin_alpha").expect("alpha texture").base_rgba(), alpha.data.as_slice());
    assert_eq!(store.load_texture("photo").expect("opaque texture").mips.len(), 7);
    store.load_texture("sub/deep").expect("nested texture");
    let overlay = store.read_bytes("ui/overlay", "ktx2").expect("ui image");
    assert_eq!(ktx2_format(&overlay), (Some(ktx2::Format::R8G8B8A8_UNORM), 1));
    assert_eq!(decode_ktx2_rgba(&overlay).expect("loader").width, 32);
    for name in ["beep", "tone_stereo"] {
        let sound = store.load_sound(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(sound.sample_rate, 48_000, "{name}");
    }
    assert_eq!(store.load_sound("tone_stereo").expect("stereo").channels, 2);
    assert_eq!(store.origin("sounds/HELI2"), Some("inputs"));
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn documentation_at_the_mod_root_is_ignored_but_hashed() {
    let scratch = Scratch::new("docs");
    let source = scratch.src("docs");
    write_mod(
        &source,
        "docs",
        &[
            ("README", b"x"),
            ("readme.md", b"x"),
            ("README.txt", b"x"),
            ("LICENSE", b"x"),
            ("LICENSE-MIT.txt", b"x"),
            ("Credits.TXT", b"x"),
            ("CREDITS.md", b"x"),
            ("changelog.md", b"x"),
            ("notes.txt", b"x"),
            ("textures/WHITETEX.ktx2", &base_bytes("textures/WHITETEX.ktx2")),
        ],
    );
    let report = scratch.add(&source).expect("documentation does not stop the build");
    assert_eq!(report.build.resources, ["textures/WHITETEX"]);
    let built = scratch.mods().join(".built/docs");
    assert!(!built.join("README").exists() && !built.join("readme.md").exists(), "documentation is not copied");
    let record = BuildRecord::read(&built).expect("build.toml");
    for name in ["README", "readme.md", "LICENSE", "Credits.TXT", "notes.txt"] {
        assert!(record.sources.iter().any(|s| s.path == name), "{name} is part of the source hash");
    }
    let listed = modpack::list(&base_content(), &scratch.mods()).expect("list");
    assert_eq!(listed.mods[0].resources.len(), 1, "{:?}", listed.mods[0].resources);
    assert_eq!(listed.mods[0].state, ModState::Ok);
    // Editing the documentation makes the mod stale: it is source.
    std::fs::write(scratch.mods().join("docs/README"), b"changed").expect("edit readme");
    assert!(scratch.store().mods().is_empty());
    assert!(scratch.store().warnings().iter().any(|w| w.contains("docs")), "{:?}", scratch.store().warnings());
    modpack::build(&base_content(), &scratch.mods(), Some("docs")).expect("rebuild");
    assert_eq!(scratch.store().mods().len(), 1);

    // Only the mod root is exempt, and only documentation names.
    for (id, name) in [
        ("deep", "extras/notes.txt"),
        ("tex", "textures/readme.txt"),
        ("data", "data.json"),
        ("lic", "licence-notes.pdf"),
    ] {
        let source = scratch.src(id);
        write_mod(&source, id, &[(name, b"x"), ("textures/WHITETEX.ktx2", &base_bytes("textures/WHITETEX.ktx2"))]);
        let message = error(scratch.add(&source));
        assert!(message.contains(name), "{id}: {message}");
    }
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn installed_skips_entries_it_cannot_read_and_only_lowercase_zip_is_an_archive() {
    let scratch = Scratch::new("installed");
    let source = scratch.src("good");
    write_mod(&source, "good", &[("textures/WHITETEX.ktx2", &base_bytes("textures/WHITETEX.ktx2"))]);
    scratch.add(&source).expect("add");
    // A dangling symbolic link in mods/ makes its metadata fail: a warning, not a failed command.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(scratch.root.join("nowhere"), scratch.mods().join("dangling")).expect("symlink");
        let listed = modpack::list(&base_content(), &scratch.mods()).expect("list survives the unreadable entry");
        assert!(listed.warnings.iter().any(|w| w.contains("dangling")), "{:?}", listed.warnings);
        assert_eq!(listed.mods.len(), 1);
        let outcome = modpack::build(&base_content(), &scratch.mods(), None).expect("build survives it too");
        assert!(outcome.warnings.iter().any(|w| w.contains("dangling")), "{:?}", outcome.warnings);
        assert_eq!(outcome.reports.len(), 1);
        assert!(outcome.failures.is_empty(), "{:?}", outcome.failures);
    }
    // `.ZIP` is not an archive (the runtime only reads lowercase `.zip`): ignored by build and list, refused by add.
    let manifest = mod_toml("upper");
    stored(&scratch.mods().join("upper.ZIP"), &[("mod.toml", manifest.as_bytes())]);
    let outcome = modpack::build(&base_content(), &scratch.mods(), None).expect("build");
    assert!(outcome.reports.iter().all(|r| r.id != "upper") && outcome.failures.is_empty(), "{outcome:?}");
    assert!(modpack::list(&base_content(), &scratch.mods()).expect("list").mods.iter().all(|m| m.id != "upper"));
    let loose = scratch.root.join("src/loose.ZIP");
    stored(&loose, &[("mod.toml", mod_toml("loose").as_bytes())]);
    assert!(error(scratch.add(&loose)).contains("folder or a .zip file"));
}
