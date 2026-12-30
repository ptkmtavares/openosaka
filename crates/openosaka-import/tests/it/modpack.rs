//! The mod manifest, the layer writer and the mod install pipeline (safety, ordering, rebuilds), on data built in
//! code against a synthetic base. Cases that need OSAKA's real models are in `original/modpack.rs`.
use crate::support::mod_anim::{doc, rot, trans};
use crate::support::modpack::{
    Scratch, error, mod_toml, stored, synthetic_sound, synthetic_texture, tree_of, write_files, write_mod, write_zip,
};
use openosaka_content::contract::{DYNAMICS_BONE, HAIR_NAMES};
use openosaka_content::{ContentStore, Origin};
use openosaka_import::modpack::{self, ModState};
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

#[test]
fn the_content_writer_accepts_patch_logical_names() {
    // `models/<M>.meshes` and `models/<M>.materials` have a dot in the logical name; the layer format and the
    // store carry them without any special case.
    let dir = openosaka_testkit::Scratch::new("modpack-writer");
    let mut writer = openosaka_import::ContentWriter::new(&dir.join("base")).expect("writer");
    writer.put("models/OSAKA.meshes", "glb", b"glb bytes").expect("dotted logical name");
    writer.put("models/OSAKA.materials", "toml", b"toml bytes").expect("dotted logical name");
    writer.finish(Vec::new(), Vec::new()).expect("finish");
    let store = ContentStore::open_with_mods(&dir, &dir.join("none")).expect("open");
    assert_eq!(store.read_bytes("models/OSAKA.meshes", "glb").expect("read"), b"glb bytes");
    assert_eq!(store.read_bytes("models/osaka.materials", "toml").expect("read"), b"toml bytes");
    assert_eq!(store.list_prefix("models/OSAKA."), ["models/OSAKA.materials", "models/OSAKA.meshes"]);
}

#[test]
fn mod_audio_event_build_checks_selectors_and_sound_duration() {
    use crate::support::mod_inputs::wav;
    let cases = [
        ("valid", "trigger = 'action-start', action = 'stand'", 480, true),
        ("unknown action", "trigger = 'action-start', action = 'Stand'", 480, false),
        ("wrong class", "trigger = 'item-shown', item = 'greenCap'", 480, false),
        ("condition", "trigger = 'poke', when = function(f) return f.hour < 12 end", 480, true),
        ("condition that is no function", "trigger = 'poke', when = true", 480, false),
        ("condition of a manual sound", "trigger = 'manual', when = function(f) return true end", 480, false),
        ("extra selector", "trigger = 'shop-offer', item = 'greenCap', action = 'stand'", 480, false),
        ("retired trigger", "trigger = 'action-frame', action = 'stand', frame = 1", 480, false),
        ("at duration limit", "trigger = 'action-start', action = 'stand'", 480_000, true),
        ("too long", "trigger = 'action-start', action = 'stand'", 481_000, false),
    ];
    for (name, selector, frames, valid) in cases {
        let scratch = openosaka_testkit::Scratch::new("sound-event-build");
        let content = scratch.join("content");
        openosaka_import::ContentWriter::new(&content.join("base"))
            .expect("writer")
            .finish(Vec::new(), Vec::new())
            .expect("base");
        let source = scratch.join("source");
        let manifest = b"api = 5\nid = 'test'\nname = 'Test'\nversion = '1'\n";
        let sound = wav(1, 48_000, &vec![0; frames]);
        let declaration = format!(
            "data:extend {{ {{ type = 'audio_event', name = 'test:tap', sound = 'openosaka-mod/test/tap', {selector} }} }}"
        );
        write_mod(
            &source,
            "test",
            &[
                ("mod.toml", manifest),
                ("rules/sound.luau", declaration.as_bytes()),
                ("sounds/openosaka-mod/test/tap.wav", &sound),
            ],
        );
        let result = openosaka_import::modpack::add(&content, &scratch.join("mods"), &source);
        assert_eq!(result.is_ok(), valid, "{name}: {result:?}");
        if valid {
            let store = ContentStore::open_with_mods(&content, &scratch.join("mods")).expect("store");
            assert_eq!(
                openosaka_rules::Ruleset::with_mods(store.mod_rules()).expect("rules").tables().audio_events[0].name,
                "test:tap"
            );
        }
    }
}

#[test]
fn mod_ambience_build_refuses_a_sound_that_would_play_nothing() {
    use crate::support::mod_inputs::wav;
    for (sound, valid) in
        [("openosaka-mod/test/hum", true), ("openosaka-mod/test/hmu", false), ("ED_MIX_MASTER", false)]
    {
        let scratch = openosaka_testkit::Scratch::new("ambience-build");
        let content = scratch.join("content");
        openosaka_import::ContentWriter::new(&content.join("base"))
            .expect("writer")
            .finish(Vec::new(), Vec::new())
            .expect("base");
        let source = scratch.join("source");
        let declaration = format!("data:extend {{ {{ type = 'ambience', name = 'test:hum', sound = '{sound}' }} }}");
        write_mod(
            &source,
            "test",
            &[
                ("mod.toml", b"api = 5\nid = 'test'\nname = 'Test'\nversion = '1'\n"),
                ("rules/sound.luau", declaration.as_bytes()),
                ("sounds/openosaka-mod/test/hum.wav", &wav(1, 48_000, &[0; 480])),
            ],
        );
        let result = modpack::add(&content, &scratch.join("mods"), &source);
        match result {
            Ok(_) => assert!(valid, "{sound} builds"),
            Err(refused) => {
                let refused = refused.to_string();
                assert!(!valid && refused.contains("ambience `test:hum`"), "{sound}: {refused}");
            }
        }
    }
}

#[test]
fn mod_decoration_count_and_declaration_size_limits() {
    for (count, size, expected_error) in [
        (32, 0, None),
        (33, 0, Some("at most 32 decorations")),
        (1, 16_384, None),
        (1, 16_385, Some("declaration exceeds 16384 bytes")),
    ] {
        let scratch = openosaka_testkit::Scratch::new("decoration-limits");
        let content = scratch.join("content");
        openosaka_import::ContentWriter::new(&content.join("base"))
            .expect("writer")
            .finish(Vec::new(), Vec::new())
            .expect("base");
        let source = scratch.join("source");
        openosaka_import::modpack::init_decor("test", &source).expect("starter");
        let models = source.join("models/openosaka-mod/test/decor");
        let model = std::fs::read(models.join("marker.glb")).unwrap();
        std::fs::remove_file(models.join("marker.glb")).unwrap();
        std::fs::remove_file(source.join("decor/marker.toml")).unwrap();
        std::fs::remove_dir_all(source.join("anims")).unwrap();
        for index in 0..count {
            let slug = format!("item-{index:02}");
            let mut text = String::from("position = [0.0, 25.0, 0.0]\n");
            if size > 0 {
                text.push('#');
                text.push_str(&"x".repeat(size - text.len()));
            }
            std::fs::write(source.join(format!("decor/{slug}.toml")), text).unwrap();
            std::fs::write(models.join(format!("{slug}.glb")), &model).unwrap();
        }
        let mods = scratch.join("mods");
        let result = openosaka_import::modpack::add(&content, &mods, &source);
        if let Some(expected) = expected_error {
            let message = result.expect_err("over-limit decoration").to_string();
            assert!(message.contains(expected), "{message}");
        } else {
            result.expect("within decoration limits");
            let store = ContentStore::open_with_mods(&content, &mods).expect("store");
            assert_eq!(store.room_decorations().len(), count);
        }
    }
}

fn assert_nothing_installed(scratch: &Scratch) {
    // `mods/.lock` is the writer lock; nothing else may be left by a refused mod.
    let left: Vec<_> = tree_of(&scratch.mods()).into_keys().filter(|path| path != ".lock").collect();
    assert!(left.is_empty(), "a refused mod must leave nothing in mods/ ({left:?})");
}

fn texture_mod(scratch: &Scratch, id: &str, texture: &str) -> PathBuf {
    let dir = scratch.src(id);
    write_mod(&dir, id, &[(&format!("textures/{texture}.ktx2"), &synthetic_texture())]);
    dir
}
#[test]
fn invalid_mod_sources_are_refused_without_installing() {
    let scratch = Scratch::synthetic("invalid-sources");
    let white = synthetic_texture();
    let behavior = format!("{}\n[behavior]\nscript = \"x.lua\"\n", mod_toml("behavior"));
    type Case<'a> = (&'a str, &'a [(&'a str, &'a [u8])], &'a [&'a str]);
    let cases: &[Case<'_>] = &[
        ("deep", &[("extras/notes.txt", b"hello"), ("textures/WHITETEX.ktx2", &white)], &["extras/notes.txt"]),
        ("png", &[("textures/skin.png", b"\x89PNG"), ("textures/WHITETEX.ktx2", &white)], &["textures/skin.png"]),
        ("badktx", &[("textures/bad.ktx2", b"not a ktx2 file")], &["textures/bad.ktx2"]),
        ("badopus", &[("sounds/bad.opus", b"OggS truncated")], &["sounds/bad.opus"]),
        ("badglb", &[("anims/bad.glb", b"glTF")], &["anims/bad.glb"]),
        (
            "behavior",
            &[("mod.toml", behavior.as_bytes()), ("textures/WHITETEX.ktx2", &white)],
            &["unknown field", "behavior"],
        ),
    ];
    for (id, files, names) in cases {
        let message = scratch.refused(id, files);
        for name in *names {
            assert!(message.contains(name), "{id}: {name:?} is not named in {message}");
        }
        assert_nothing_installed(&scratch);
    }
    for extension in ["fbx", "blend", "txt", "json"] {
        let file = format!("models/PROP.{extension}");
        let id = format!("format-{extension}");
        let message = scratch.refused(&id, &[(file.as_str(), b"x")]);
        for name in [file.as_str(), "unrecognized", "glTF"] {
            assert!(message.contains(name), "{id}: {name:?} is not named in {message}");
        }
        assert_nothing_installed(&scratch);
    }
    let source = scratch.src("nomanifest");
    write_files(&source, &[("textures/WHITETEX.ktx2", &white)]);
    assert!(error(scratch.add(&source)).contains("mod.toml"));
    assert_nothing_installed(&scratch);
}

#[test]
fn zip_slip_absolute_backslash_and_symlink_are_rejected_before_writing() {
    let bytes = synthetic_texture();
    let manifest = mod_toml("evil");
    let cases: [(&str, &str); 6] = [
        ("../escape.ktx2", "zip-slip"),
        ("textures/../../escape.ktx2", "zip-slip"),
        ("/absolute/escape.ktx2", "absolute path"),
        ("textures\\escape.ktx2", "\\"),
        ("C:escape.ktx2", "Windows drive path"),
        ("textures//escape.ktx2", "empty path component"),
    ];
    for (name, why) in cases {
        let scratch = Scratch::synthetic("slip");
        let source = scratch.root.join("src/evil.zip");
        stored(&source, &[("mod.toml", manifest.as_bytes()), (name, &bytes)]);
        let message = error(scratch.add(&source));
        assert!(message.contains(why), "{name:?}: {message}");
        assert_nothing_installed(&scratch);
        assert!(!scratch.root.join("escape.ktx2").exists());
    }

    let scratch = Scratch::synthetic("symlink");
    let source = scratch.root.join("src/evil.zip");
    {
        let mut zip = ZipWriter::new(
            File::create({
                std::fs::create_dir_all(source.parent().expect("parent")).expect("dirs");
                &source
            })
            .expect("create"),
        );
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file("mod.toml", options).expect("entry");
        zip.write_all(manifest.as_bytes()).expect("data");
        zip.add_symlink("textures/link.ktx2", "/absolute/escape.ktx2", options).expect("symlink");
        zip.finish().expect("finish");
    }
    let message = error(scratch.add(&source));
    assert!(message.contains("symbolic link"), "{message}");
    assert_nothing_installed(&scratch);

    // A folder with a symbolic link is refused the same way.
    #[cfg(unix)]
    {
        let folder = scratch.src("linked");
        write_mod(&folder, "evil", &[]);
        std::fs::create_dir_all(folder.join("textures")).expect("dirs");
        std::os::unix::fs::symlink(scratch.root.join("outside.ktx2"), folder.join("textures/link.ktx2"))
            .expect("symlink");
        let message = error(scratch.add(&folder));
        assert!(message.contains("symbolic link"), "{message}");
        assert_nothing_installed(&scratch);
    }

    // Not a zip, not a folder.
    let text = scratch.root.join("src/readme.txt");
    write_files(&scratch.root.join("src"), &[("readme.txt", b"hello")]);
    assert!(error(scratch.add(&text)).contains("folder or a .zip file"));
    let truncated = scratch.root.join("src/broken.zip");
    std::fs::write(&truncated, b"PK\x03\x04 not really").expect("write");
    assert!(error(scratch.add(&truncated)).contains("invalid zip"));
    assert_nothing_installed(&scratch);
}
#[test]
fn zip_bomb_and_entry_count_limits() {
    let scratch = Scratch::synthetic("bomb");
    let source = scratch.root.join("src/bomb.zip");
    let zeros = vec![0u8; 16 << 20];
    write_zip(
        &source,
        &[("mod.toml", mod_toml("bomb").as_bytes()), ("textures/zeros.ktx2", &zeros)],
        CompressionMethod::Deflated,
    );
    let message = error(scratch.add(&source));
    assert!(message.contains("decompression ratio") && message.contains("textures/zeros.ktx2"), "{message}");
    assert_nothing_installed(&scratch);

    let source = scratch.root.join("src/many.zip");
    let names: Vec<String> = (0..=20_000).map(|n| format!("textures/n{n}.ktx2")).collect();
    let manifest = mod_toml("many");
    let mut entries: Vec<(&str, &[u8])> = vec![("mod.toml", manifest.as_bytes())];
    entries.extend(names.iter().map(|name| (name.as_str(), &b""[..])));
    stored(&source, &entries);
    let message = error(scratch.add(&source));
    assert!(message.contains("entries") && message.contains("20000"), "{message}");
    assert_nothing_installed(&scratch);
}
#[test]
fn duplicate_zip_entries_rejected() {
    let bytes = synthetic_texture();
    let manifest = mod_toml("dup");
    // Names that differ only by case collide on case-insensitive file systems and in the store.
    let scratch = Scratch::synthetic("dupcase");
    let source = scratch.root.join("src/dup.zip");
    stored(&source, &[("mod.toml", manifest.as_bytes()), ("textures/A.ktx2", &bytes), ("textures/a.ktx2", &bytes)]);
    let message = error(scratch.add(&source));
    assert!(message.contains("duplicate entries") && message.contains("textures/A.ktx2"), "{message}");
    assert_nothing_installed(&scratch);

    // The very same name twice: the zip writer refuses to write it, so a second name of the same length is
    // renamed in the finished archive (central directory and local header).
    let source = scratch.root.join("src/exact.zip");
    stored(&source, &[("mod.toml", manifest.as_bytes()), ("textures/AAA.ktx2", &bytes), ("textures/AAB.ktx2", &bytes)]);
    let mut raw = std::fs::read(&source).expect("read zip");
    let from = b"textures/AAB.ktx2";
    let mut renamed = 0;
    for at in 0..raw.len() - from.len() {
        if &raw[at..at + from.len()] == from {
            raw[at..at + from.len()].copy_from_slice(b"textures/AAA.ktx2");
            renamed += 1;
        }
    }
    assert_eq!(renamed, 2, "local header and central directory");
    std::fs::write(&source, raw).expect("write zip");
    let message = error(scratch.add(&source));
    assert!(message.contains("duplicate entries"), "{message}");
    assert_nothing_installed(&scratch);
}
#[test]
fn build_checks_the_mod_id_against_its_folder() {
    let scratch = Scratch::synthetic("idmismatch");
    write_mod(&scratch.mods().join("foo"), "bar", &[("textures/WHITETEX.ktx2", &synthetic_texture())]);
    let message = error(modpack::build(&scratch.content(), &scratch.mods(), Some("foo")));
    assert!(message.contains("does not match") && message.contains("foo") && message.contains("bar"), "{message}");
    assert!(!scratch.mods().join(".built/foo").exists());
    let message = error(modpack::build(&scratch.content(), &scratch.mods(), Some("Foo")));
    assert!(message.contains("invalid"), "{message}");
    let message = error(modpack::build(&scratch.content(), &scratch.mods(), Some("ghost")));
    assert!(message.contains("not found"), "{message}");
}

/// `order.txt` after adding `adds` (`(id, already listed)`) to a tree whose `order.txt` held `initial`, and where
/// `mod list` puts the last mod added.
fn check_order(case: &str, initial: &str, adds: &[(&str, bool)], expected: &str, position: usize) {
    let scratch = Scratch::synthetic("order");
    std::fs::create_dir_all(scratch.mods()).expect("mods");
    std::fs::write(scratch.mods().join("order.txt"), initial).expect("order");
    for (id, listed) in adds {
        let report =
            scratch.add(&texture_mod(&scratch, id, "WHITETEX")).unwrap_or_else(|e| panic!("{case}: add {id}: {e}"));
        assert_eq!(report.order_added, !listed, "{case}: `{id}` listed before adding it: {listed}");
    }
    assert_eq!(scratch.order(), expected, "{case}");
    let last = adds.last().expect("a mod was added").0;
    let listing = modpack::list(&scratch.content(), &scratch.mods()).expect("list");
    let entry = listing.mods.iter().find(|m| m.id == last).unwrap_or_else(|| panic!("{case}: {last} not listed"));
    assert_eq!((entry.position, &entry.state), (Some(position), &ModState::Ok), "{case}");
    assert_eq!(scratch.store().mods().len(), adds.len(), "{case}");
}

#[test]
fn add_keeps_the_order_file_as_the_user_wrote_it() {
    // `listed` is already in order.txt (without a trailing newline): no duplicate line.
    check_order(
        "hand-edited",
        "# my order\r\nfirst\r\n\r\nlisted",
        &[("second", false), ("listed", true)],
        "# my order\r\nfirst\r\n\r\nlisted\r\nsecond\r\n",
        2,
    );
    // A UTF-8 BOM before the first line does not hide the mod listed there.
    check_order("bom", "\u{feff}first\r\nlisted\r\n", &[("first", true)], "\u{feff}first\r\nlisted\r\n", 1);
}
#[test]
fn add_twice_requires_rebuild_not_duplicate_order_line() {
    let scratch = Scratch::synthetic("twice");
    let source = texture_mod(&scratch, "twice", "WHITETEX");
    scratch.add(&source).expect("first add");
    let message = error(scratch.add(&source));
    assert!(message.contains("already exists"), "{message}");
    assert_eq!(scratch.order(), "twice\n");
    // The installed copy is edited in mods/ and rebuilt; the order line stays single.
    write_files(&scratch.mods().join("twice"), &[("sounds/HELI2.opus", &synthetic_sound())]);
    assert!(scratch.store().mods().is_empty(), "the edited source is stale until it is rebuilt");
    let outcome = modpack::build(&scratch.content(), &scratch.mods(), Some("twice")).expect("rebuild");
    assert_eq!(outcome.reports[0].resources, ["sounds/HELI2", "textures/WHITETEX"]);
    assert_eq!(scratch.order(), "twice\n");
    assert_eq!(scratch.store().mods().len(), 1);
}
#[test]
fn build_failure_leaves_previous_built_dir_untouched() {
    let scratch = Scratch::synthetic("atomic");
    let source = texture_mod(&scratch, "atomic", "WHITETEX");
    scratch.add(&source).expect("add");
    let built = scratch.mods().join(".built/atomic");
    let before = tree_of(&built);
    assert!(before.contains_key("content.toml"), "{:?}", before.keys().collect::<Vec<_>>());
    // The source gains a corrupt file: the rebuild fails and the layer on disk is the one built before.
    write_files(&scratch.mods().join("atomic"), &[("sounds/bad.opus", b"not opus")]);
    let message = error(modpack::build(&scratch.content(), &scratch.mods(), Some("atomic")));
    assert!(message.contains("sounds/bad.opus"), "{message}");
    assert_eq!(tree_of(&built), before);
    let tmp: Vec<_> = tree_of(&scratch.mods().join(".built")).into_keys().filter(|p| p.contains(".tmp-")).collect();
    assert!(tmp.is_empty(), "{tmp:?}");
    // The game keeps ignoring the now stale mod; fixing the source and rebuilding replaces the layer.
    assert!(scratch.store().mods().is_empty());
    std::fs::remove_file(scratch.mods().join("atomic/sounds/bad.opus")).expect("remove");
    modpack::build(&scratch.content(), &scratch.mods(), Some("atomic")).expect("fixed rebuild");
    assert_eq!(tree_of(&built), before);
    assert_eq!(scratch.store().mods().len(), 1);
}
#[test]
fn build_all_builds_in_order_and_reports_every_refused_mod() {
    let scratch = Scratch::synthetic("all");
    std::fs::create_dir_all(scratch.mods()).expect("mods");
    for id in ["a-mod", "b-mod", "c-mod"] {
        let files: Vec<(&str, Vec<u8>)> = match id {
            "b-mod" => vec![("sounds/bad.opus", b"junk".to_vec())],
            _ => vec![("textures/WHITETEX.ktx2", synthetic_texture())],
        };
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (*n, b.as_slice())).collect();
        write_mod(&scratch.mods().join(id), id, &refs);
    }
    std::fs::write(scratch.mods().join("order.txt"), "c-mod\na-mod\nb-mod\n").expect("order");
    let outcome = modpack::build(&scratch.content(), &scratch.mods(), None).expect("build all");
    let message = outcome.failures.join("\n");
    assert!(
        message.contains("b-mod") && message.contains("sounds/bad.opus") && !message.contains("a-mod"),
        "{message}"
    );
    assert_eq!(outcome.failures.len(), 1, "{:?}", outcome.failures);
    // The mods that passed are in the outcome even though another one failed.
    let passed: Vec<&str> = outcome.reports.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(passed, ["c-mod", "a-mod"]);
    let store = scratch.store();
    let ids: Vec<&str> = store.mods().iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["c-mod", "a-mod"], "the good mods were built in load order");
    assert!(store.warnings().iter().any(|w| w.contains("b-mod")), "{:?}", store.warnings());
    // Fix it and build everything.
    std::fs::remove_file(scratch.mods().join("b-mod/sounds/bad.opus")).expect("remove");
    write_files(&scratch.mods().join("b-mod"), &[("textures/WHITETEX.ktx2", &synthetic_texture())]);
    let outcome = modpack::build(&scratch.content(), &scratch.mods(), None).expect("build all");
    assert!(outcome.failures.is_empty(), "{:?}", outcome.failures);
    let built: Vec<&str> = outcome.reports.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(built, ["c-mod", "a-mod", "b-mod"]);
    assert_eq!(scratch.store().mods().len(), 3);
    let nothing = modpack::build(&scratch.content(), &scratch.root.join("nothing"), None).expect("no mods dir");
    assert!(nothing.reports.is_empty() && nothing.failures.is_empty());
}
#[test]
fn list_reports_conflict_between_two_mods() {
    let scratch = Scratch::synthetic("conflict");
    // The same texture twice, the second spelling it in another case: one resource, base spelling, last mod wins.
    scratch.add(&texture_mod(&scratch, "first", "WHITETEX")).expect("first");
    scratch.add(&texture_mod(&scratch, "second", "whitetex")).expect("second");
    scratch.add(&texture_mod(&scratch, "third", "my_own_texture")).expect("third");
    let store = scratch.store();
    assert_eq!(store.origin("textures/WHITETEX"), Some(Origin::Mod("second")));
    let report = modpack::list(&scratch.content(), &scratch.mods()).expect("list");
    let ids: Vec<&str> = report.mods.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["first", "second", "third"]);
    assert!(report.mods.iter().all(|m| m.state == ModState::Ok));
    assert_eq!(report.mods[1].position, Some(2));
    assert_eq!(report.mods[0].name.as_deref(), Some("Mod first"));
    assert_eq!(report.mods[0].version.as_deref(), Some("1.0.0"));
    assert_eq!(report.conflicts.len(), 1, "{:?}", report.conflicts);
    assert_eq!(report.conflicts[0].resource.to_ascii_lowercase(), "textures/whitetex");
    assert_eq!(report.conflicts[0].mods, ["first", "second"]);
    assert!(report.mods[0].resources[0].replaces_base, "WHITETEX exists in the base");
    assert!(!report.mods[2].resources[0].replaces_base, "a new texture adds, it does not replace");
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}
#[test]
fn list_flags_stale_mod() {
    let scratch = Scratch::synthetic("stale");
    scratch.add(&texture_mod(&scratch, "fresh", "WHITETEX")).expect("fresh");
    scratch.add(&texture_mod(&scratch, "edited", "my_texture")).expect("edited");
    scratch.add(&texture_mod(&scratch, "gone", "other_texture")).expect("gone");
    write_files(&scratch.mods().join("edited"), &[("textures/second.ktx2", &synthetic_texture())]);
    std::fs::remove_dir_all(scratch.mods().join("gone")).expect("delete source");
    // Installed by hand, listed nowhere.
    write_mod(&scratch.mods().join("unlisted"), "unlisted", &[]);
    // Listed, never built.
    write_mod(&scratch.mods().join("unbuilt"), "unbuilt", &[("textures/x.ktx2", &synthetic_texture())]);
    std::fs::write(scratch.mods().join("order.txt"), "fresh\nedited\ngone\nunbuilt\n").expect("order");

    let report = modpack::list(&scratch.content(), &scratch.mods()).expect("list");
    let state =
        |id: &str| report.mods.iter().find(|m| m.id == id).unwrap_or_else(|| panic!("{id} not listed")).state.clone();
    assert_eq!(state("fresh"), ModState::Ok);
    assert_eq!(state("edited"), ModState::Stale);
    assert_eq!(state("unbuilt"), ModState::Stale);
    assert!(matches!(state("gone"), ModState::Ignored(reason) if reason.contains("gone")), "source deleted");
    assert!(matches!(state("unlisted"), ModState::Disabled));
    let order: Vec<&str> = report.mods.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(order, ["fresh", "edited", "gone", "unbuilt", "unlisted"]);
    assert_eq!(report.mods[1].resources.len(), 1, "a stale mod still lists what its layer holds");
    assert!(report.warnings.iter().any(|w| w.contains("mod build edited")), "{:?}", report.warnings);
    assert!(report.conflicts.is_empty());
}

/// The rules starter builds as it is, a check of the folder is clean, and its rule file changes the weight it names.
#[test]
fn the_rules_starter_checks_and_installs() {
    let scratch = openosaka_testkit::Scratch::new("rules-starter");
    let content = scratch.join("content");
    openosaka_import::ContentWriter::new(&content.join("base"))
        .expect("writer")
        .finish(Vec::new(), Vec::new())
        .expect("base");
    let source = scratch.join("source");
    let mods = scratch.join("mods");
    openosaka_import::modpack::init_rules("fewer", &source).expect("starter");
    openosaka_import::modpack::check(&content, &mods, &source, None).expect("the starter passes the check");
    assert!(!mods.exists(), "a check installs nothing");
    openosaka_import::modpack::add(&content, &mods, &source).expect("the starter installs");
    let store = ContentStore::open_with_mods(&content, &mods).expect("store");
    let resolution = openosaka_rules::resolve(&store).expect("rules");
    let views = resolution.ruleset().prototypes().expect("prototypes");
    let record = views.iter().find(|view| view.name == "fallback_dance").expect("the record");
    assert_eq!(record.fields.get("weight").map(String::as_str), Some("25"));
}

/// A folder that is not empty or a bad id leaves nothing behind.
#[test]
fn the_rules_starter_refuses_a_bad_id_and_an_existing_folder() {
    let scratch = openosaka_testkit::Scratch::new("rules-starter-refused");
    let source = scratch.join("source");
    assert!(openosaka_import::modpack::init_rules("Bad Id", &source).is_err());
    assert!(!source.exists());
    std::fs::create_dir(&source).unwrap();
    assert!(openosaka_import::modpack::init_rules("fine", &source).is_err());
    assert!(std::fs::read_dir(&source).unwrap().next().is_none());
}

#[test]
fn build_warns_about_a_new_resource_that_nothing_names() {
    let scratch = Scratch::synthetic("unused");
    let source = scratch.root.join("source");
    let texture = synthetic_texture();
    write_mod(
        &source,
        "source",
        &[
            ("textures/WHITETEX.ktx2", &texture),
            ("textures/WHITETEY.ktx2", &texture),
            ("ui/sticker_milk.ktx2", &texture),
            ("ui/sticker_milks.ktx2", &texture),
        ],
    );
    let report = modpack::check(&scratch.content(), &scratch.mods(), &source, None).expect("check");
    assert_eq!(
        report.warnings,
        [
            "mod `source`: `textures/WHITETEY`: no model material and no rule names this new texture \
             (did you mean `textures/WHITETEX`?)",
            "mod `source`: `ui/sticker_milks`: no item is named `milks`, so the menu never shows it \
             (did you mean `ui/sticker_milk`?)",
        ]
    );
}

/// Replaces the base content by an actor with the nodes the checks of a clip and an accessory look for.
fn actor_base(scratch: &Scratch) {
    let mut actor = crate::support::mod_models::prop();
    for name in ["osakaRoot", "udeR1", "head", "headAcce", DYNAMICS_BONE].into_iter().chain(HAIR_NAMES) {
        let node = actor.node(serde_json::json!({ "name": name }));
        actor.roots.push(node);
    }
    let mut writer = openosaka_import::ContentWriter::new(&scratch.root.join("content/base")).expect("writer");
    writer.put("models/OSAKA", "glb", &crate::support::mod_models::convert_glb(&actor).expect("actor")).expect("OSAKA");
    writer.finish(Vec::new(), Vec::new()).expect("base");
}

/// A clip that carries a thing of the mod's within her reach, by its own track while it poses her, is warned about; a
/// thing that only turns or moves far from her, or a clip that does not place her, is not.
#[test]
fn build_warns_about_an_object_moved_by_a_track_while_she_is_posed() {
    let scratch = Scratch::synthetic("carried");
    actor_base(&scratch);

    let mut model = crate::support::mod_models::prop();
    for name in ["cup", "cloud"] {
        let node = model.node(serde_json::json!({ "name": name }));
        model.roots.push(node);
    }
    let turn = [[0.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 0.0]];
    let stands = || trans("osakaRoot", &[0.0, 1.0], &[[0.0; 3], [0.0; 3]]);
    let poses = || rot("udeR1", &[0.0, 1.0], &turn);
    let moves = |node| trans(node, &[0.0, 1.0], &[[0.0, 40.0, 0.0], [5.0, 40.0, 0.0]]);
    let far = trans("cloud", &[0.0, 1.0], &[[0.0, 400.0, 900.0], [5.0, 400.0, 900.0]]);
    let carried = doc(&[stands(), poses(), moves("cup")]).glb();
    let distant = doc(&[stands(), poses(), far]).glb();
    let turned = doc(&[stands(), poses(), rot("cup", &[0.0, 1.0], &turn)]).glb();
    let alone = doc(&[moves("cup")]).glb();
    let source = scratch.root.join("source");
    write_mod(
        &source,
        "source",
        &[
            ("models/CUP.glb", &model.glb()),
            ("anims/source--carried.glb", &carried),
            ("anims/source--distant.glb", &distant),
            ("anims/source--turned.glb", &turned),
            ("anims/source--alone.glb", &alone),
        ],
    );
    let report = modpack::check(&scratch.content(), &scratch.mods(), &source, None).expect("check");
    let drifting: Vec<&String> = report.warnings.iter().filter(|warning| warning.contains("drifts")).collect();
    assert_eq!(drifting.len(), 1, "{:?}", report.warnings);
    assert!(drifting[0].contains("`anims/source--carried`") && drifting[0].contains("`cup`"), "{}", drifting[0]);
}

#[test]
fn list_warns_when_the_folder_a_mod_was_added_from_has_moved_on() {
    let scratch = Scratch::synthetic("origin");
    let source = texture_mod(&scratch, "edited", "WHITETEX");
    scratch.add(&source).expect("add");
    let warnings = || modpack::changed_sources(&scratch.mods()).expect("sources compared");
    assert!(warnings().is_empty(), "{:?}", warnings());
    write_files(&source, &[("textures/more.ktx2", &synthetic_texture())]);
    assert!(warnings().iter().any(|w| w.contains("differs from the installed copy")), "{:?}", warnings());
    modpack::update(&scratch.content(), &scratch.mods(), &source).expect("update");
    assert!(warnings().is_empty(), "{:?}", warnings());
}

/// Files with the same problem share one warning, a track on a bare mesh is told from a misspelled one, and an object a
/// clip starts far away without a `visible` track is warned about.
#[test]
fn build_groups_what_several_files_share_and_tells_what_a_clip_does_wrong() {
    let scratch = Scratch::synthetic("traps");
    actor_base(&scratch);
    let mut model = crate::support::mod_models::prop();
    let mesh = model.node(serde_json::json!({ "name": "bareMesh", "mesh": 0 }));
    // Named like a joint of hers, which the clip that turns it moves.
    let joint = model.node(serde_json::json!({ "name": "DynamicsBone", "mesh": 0 }));
    let cup = model.node(serde_json::json!({ "name": "cup", "children": [mesh, joint] }));
    model.roots.push(cup);
    let moves = |from: f32, to: f32| trans("cup", &[0.0, 1.0], &[[from, 0.0, 0.0], [to, 0.0, 0.0]]);
    let source = scratch.root.join("source");
    write_mod(
        &source,
        "source",
        &[
            ("models/CUP.glb", &model.glb()),
            ("anims/source--start.glb", &doc(&[moves(500.0, 505.0)]).glb()),
            ("anims/source--leaves.glb", &doc(&[moves(5.0, 200.0)]).glb()),
            ("anims/source--goes-on.glb", &doc(&[moves(210.0, 300.0)]).glb()),
            ("anims/source--mesh.glb", &doc(&[trans("bareMesh", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]])]).glb()),
            ("anims/source--sway.glb", &doc(&[trans("DynamicsBone", &[0.0, 1.0], &[[0.0; 3], [1.0; 3]])]).glb()),
            ("textures/unrelated-one.ktx2", &synthetic_texture()),
            ("textures/another-image.ktx2", &synthetic_texture()),
            (
                "rules/items.luau",
                br#"data:extend { { type = "item", name = "greenCap2", class = "accessory", price = 1 },
                  { type = "accessory", name = "greenCap2", bucket = 0, model = "CUP", joint = "head",
                    position = { 0, 0, 0 }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 } } }"#,
            ),
        ],
    );
    let report = modpack::check(&scratch.content(), &scratch.mods(), &source, None).expect("check");
    let with = |text: &str| -> &String {
        let found: Vec<&String> = report.warnings.iter().filter(|warning| warning.contains(text)).collect();
        assert_eq!(found.len(), 1, "{text}: {:#?}", report.warnings);
        found[0]
    };
    assert!(with("new textures").contains("`textures/another-image`, `textures/unrelated-one`"));
    assert!(with("new clips").contains("`anims/source--goes-on`, `anims/source--leaves`, `anims/source--mesh`"));
    // And only that one: `DynamicsBone` is a joint of hers too.
    assert!(with("a mesh with no transform").contains("`bareMesh`"));
    assert!(with("slides it there").contains("`cup` in `anims/source--start`;"));
    assert!(with("`headAcce`").contains("`greenCap2`"));
}
