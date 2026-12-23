use crate::support::{Tree, ZERO};
use openosaka_content::{BuildRecord, ContentError, ContentStore, Origin, SourceHash, hash_file};

fn ids(store: &ContentStore) -> Vec<&str> {
    store.mods().iter().map(|m| m.id.as_str()).collect()
}

#[test]
fn later_mod_wins_and_origin_reports_it() {
    let t = Tree::new("later-wins");
    t.base(&[("models/OSAKA", "glb", b"base-model"), ("textures/FACE", "ktx2", b"base-face")], &[]);
    t.install("a", &[("textures/FACE", "ktx2", b"a-face")], &[]);
    t.install("b", &[("textures/FACE", "ktx2", b"b-face"), ("textures/NEW", "ktx2", b"b-new")], &[]);
    t.order("a\nb\n");
    let store = t.open();

    assert_eq!(ids(&store), ["a", "b"]);
    assert_eq!(store.mods()[0].name, "Mod a");
    assert_eq!(store.mods()[1].version, "1.0");
    assert_eq!(store.mods()[1].root, t.built("b"));
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    assert_eq!(store.read_bytes("textures/FACE", "ktx2").expect("face"), b"b-face");
    assert_eq!(store.read_bytes("models/OSAKA", "glb").expect("model"), b"base-model");
    assert_eq!(store.origin("textures/FACE"), Some(Origin::Mod("b")));
    assert_eq!(store.origin("textures/NEW"), Some(Origin::Mod("b")));
    assert_eq!(store.origin("models/OSAKA"), Some(Origin::Base));
    assert_eq!(store.origin("models/NOPE"), None);
    let roots = store.roots();
    assert_eq!(roots.len(), 3);
    assert_eq!(roots[0], t.content().join("base"));
    assert_eq!(roots[2], t.built("b"));
}

#[test]
fn case_insensitive_override_keeps_base_spelling() {
    let t = Tree::new("case");
    t.base(
        &[("textures/OSAKA_FACE_3", "ktx2", b"base"), ("ui/cursor_move", "ktx2", b"cur")],
        &[("ui/cursor_move", [1, 2])],
    );
    t.install(
        "m",
        &[("textures/osaka_face_3", "ktx2", b"mod"), ("ui/CURSOR_MOVE", "ktx2", b"cur2")],
        &[("ui/CURSOR_MOVE", [3, 4])],
    );
    t.order("m");
    let store = t.open();

    assert_eq!(store.list_prefix("textures/"), ["textures/OSAKA_FACE_3"]);
    assert_eq!(store.list_prefix("ui/"), ["ui/cursor_move"]);
    for spelling in ["textures/OSAKA_FACE_3", "textures/osaka_face_3", "Textures/Osaka_Face_3"] {
        assert_eq!(store.read_bytes(spelling, "ktx2").expect(spelling), b"mod", "{spelling}");
        assert_eq!(store.origin(spelling), Some(Origin::Mod("m")), "{spelling}");
    }
    assert_eq!(store.cursor_hotspot("ui/cursor_move"), Some((3, 4)));
    assert_eq!(store.cursor_hotspot("UI/CURSOR_MOVE"), Some((3, 4)));
    let wrong = store.read_bytes("textures/osaka_face_3", "glb").expect_err("extension still checked");
    assert!(matches!(wrong, ContentError::Contract(_)), "{wrong}");
}

#[test]
fn loaders_accept_case_insensitive_kind_prefixes() {
    let t = Tree::new("kind-prefix");
    t.base(&[("sounds/tap", "opus", b"invalid opus")], &[]);
    let store = t.open();
    for name in ["tap", "sounds/tap", "Sounds/tap"] {
        assert!(!matches!(store.load_sound(name), Err(ContentError::Missing(_))), "{name}");
    }
}

#[test]
fn proposed_order_keeps_only_first_occurrence() {
    let t = Tree::new("ordered-duplicates");
    t.base(&[("textures/base", "ktx2", b"base")], &[]);
    t.install("a", &[("textures/A", "ktx2", b"a")], &[]);
    let order = vec!["a".to_owned(), "a".to_owned()];
    let store = ContentStore::open_ordered(&t.content(), &t.mods(), &order).expect("open order");
    assert_eq!(ids(&store), ["a"]);
    assert_eq!(store.warnings().len(), 1);
}

#[test]
fn rejects_cursor_hotspots_that_do_not_fit() {
    let t = Tree::new("cursor-overflow");
    t.base(&[("ui/cursor", "ktx2", b"image")], &[("ui/cursor", [65536, 0])]);
    assert!(ContentStore::open(&t.content()).is_err());
}

#[test]
fn list_prefix_merges_layers_sorted() {
    let t = Tree::new("merge");
    t.base(&[("textures/B", "ktx2", b"1"), ("textures/D", "ktx2", b"1"), ("sounds/s", "opus", b"1")], &[]);
    t.install("m", &[("textures/A", "ktx2", b"2"), ("textures/d", "ktx2", b"2"), ("textures/c", "ktx2", b"2")], &[]);
    t.order("m");
    let store = t.open();

    assert_eq!(store.list_prefix("textures/"), ["textures/A", "textures/B", "textures/D", "textures/c"]);
    assert_eq!(store.list_prefix("TEXTURES/b"), ["textures/B"]);
    assert_eq!(store.list_prefix("sounds/"), ["sounds/s"]);
    assert!(store.list_prefix("anims/").is_empty());
}

#[test]
fn stale_mod_is_ignored_with_warning() {
    let t = Tree::new("stale");
    t.base(&[("textures/FACE", "ktx2", b"base")], &[]);
    t.install("fresh", &[("textures/X", "ktx2", b"x")], &[]);
    t.install("old", &[("textures/FACE", "ktx2", b"mod")], &[]);
    t.order("fresh\nold\n");
    assert_eq!(ids(&t.open()), ["fresh", "old"]);

    let mut bytes = std::fs::read(t.mods().join("old/files/0.bin")).expect("read source");
    bytes[0] ^= 1;
    std::fs::write(t.mods().join("old/files/0.bin"), bytes).expect("alter source");
    let store = t.open();

    assert_eq!(ids(&store), ["fresh"]);
    assert_eq!(store.warnings().len(), 1, "{:?}", store.warnings());
    assert!(store.warnings()[0].contains("openosaka mod build old"), "{}", store.warnings()[0]);
    assert_eq!(store.read_bytes("textures/FACE", "ktx2").expect("face"), b"base");
    assert_eq!(store.origin("textures/FACE"), Some(Origin::Base));
    assert_eq!(store.origin("textures/X"), Some(Origin::Mod("fresh")));

    // A file added to or removed from the source also makes it stale.
    t.install("old", &[("textures/FACE", "ktx2", b"mod")], &[]);
    std::fs::write(t.mods().join("old/extra.txt"), "x").expect("add source file");
    assert_eq!(ids(&t.open()), ["fresh"]);
    std::fs::remove_file(t.mods().join("old/extra.txt")).expect("remove extra");
    std::fs::remove_file(t.mods().join("old/files/0.bin")).expect("remove source file");
    assert_eq!(ids(&t.open()), ["fresh"]);
}

#[test]
fn missing_build_toml_is_ignored() {
    let t = Tree::new("no-build");
    t.base(&[("textures/FACE", "ktx2", b"base")], &[]);
    t.install("m", &[("textures/FACE", "ktx2", b"mod")], &[]);
    t.order("m\n");
    std::fs::remove_file(t.built("m").join("build.toml")).expect("remove build.toml");
    let store = t.open();

    assert!(store.mods().is_empty());
    assert_eq!(store.warnings().len(), 1, "{:?}", store.warnings());
    assert!(store.warnings()[0].contains("openosaka mod build m"), "{}", store.warnings()[0]);
    assert_eq!(store.origin("textures/FACE"), Some(Origin::Base));

    // No converted layer at all, and a layer whose source vanished, are ignored the same way.
    t.install("gone", &[("textures/G", "ktx2", b"g")], &[]);
    t.order("m\ngone\n");
    std::fs::remove_dir_all(t.mods().join("gone")).expect("delete source");
    let store = t.open();
    assert!(store.mods().is_empty());
    assert_eq!(store.warnings().len(), 2, "{:?}", store.warnings());
    std::fs::remove_dir_all(t.built("gone")).expect("delete layer");
    assert_eq!(t.open().warnings().len(), 2);
}

#[test]
fn order_txt_tolerates_blank_comment_crlf_duplicates_and_missing_ids() {
    let t = Tree::new("order");
    t.base(&[("textures/FACE", "ktx2", b"base")], &[]);
    t.install("a", &[("textures/FACE", "ktx2", b"a")], &[]);
    t.install("b", &[("textures/FACE", "ktx2", b"b")], &[]);
    t.order("\r\n# comment\r\n\r\n  a  \r\na\r\nghost\r\nBad Id\r\n../escape\r\nb");
    let store = t.open();

    assert_eq!(ids(&store), ["a", "b"]);
    // Repeated `a`, missing `ghost`, invalid `Bad Id` and `../escape`: one warning each.
    assert_eq!(store.warnings().len(), 4, "{:?}", store.warnings());
    assert!(store.warnings().iter().any(|w| w.contains("ghost")));
    assert_eq!(store.origin("textures/FACE"), Some(Origin::Mod("b")));

    t.order("");
    let store = t.open();
    assert!(store.mods().is_empty() && store.warnings().is_empty());
}

#[test]
fn oversized_or_invalid_order_is_not_applied() {
    let t = Tree::new("order-limit");
    t.base(&[("textures/FACE", "ktx2", b"base")], &[]);
    t.install("a", &[("textures/FACE", "ktx2", b"a")], &[]);
    let mut order = String::from("a\n#");
    order.push_str(&"x".repeat(openosaka_content::MAX_ORDER_BYTES as usize - order.len()));
    t.order(&order);
    assert_eq!(ids(&t.open()), ["a"]);
    order.push('x');
    t.order(&order);
    let store = t.open();
    assert!(store.mods().is_empty());
    assert!(store.warnings().iter().any(|warning| warning.contains("exceeds the")), "{:?}", store.warnings());
    std::fs::write(t.mods().join("order.txt"), [0xff]).unwrap();
    let store = t.open();
    assert!(store.mods().is_empty());
    assert!(store.warnings().iter().any(|warning| warning.contains("order.txt unreadable")), "{:?}", store.warnings());
}

#[test]
fn mod_with_behavior_section_or_unknown_api_is_ignored() {
    let t = Tree::new("api");
    t.base(&[("textures/FACE", "ktx2", b"base")], &[]);
    for id in ["good", "behavior", "api2", "api3", "api4", "buildapi2", "wrongid", "notoml"] {
        t.install(id, &[("textures/FACE", "ktx2", id.as_bytes())], &[]);
    }
    let mod_toml =
        |id: &str, api: u32, extra: &str| format!("api = {api}\nid = \"{id}\"\nname = \"n\"\nversion = \"1\"\n{extra}");
    std::fs::write(t.built("behavior").join("mod.toml"), mod_toml("behavior", 5, "\n[behavior]\nscript = \"x\"\n"))
        .expect("write");
    std::fs::write(t.built("api2").join("mod.toml"), mod_toml("api2", 2, "")).expect("write");
    std::fs::write(t.built("api3").join("mod.toml"), mod_toml("api3", 3, "")).expect("write");
    std::fs::write(t.built("api4").join("mod.toml"), mod_toml("api4", 4, "")).expect("write");
    std::fs::write(t.built("wrongid").join("mod.toml"), mod_toml("other", 5, "")).expect("write");
    std::fs::remove_file(t.built("notoml").join("mod.toml")).expect("remove");
    let mut record = BuildRecord::read(&t.built("buildapi2")).expect("read build.toml");
    record.api = 1;
    record.write(&t.built("buildapi2")).expect("write build.toml");
    t.order("behavior\napi2\napi3\napi4\nbuildapi2\nwrongid\nnotoml\ngood\n");
    let store = t.open();

    assert_eq!(ids(&store), ["good"]);
    assert_eq!(store.warnings().len(), 7, "{:?}", store.warnings());
    assert!(store.warnings().iter().any(|warning| warning.contains("openosaka mod build buildapi2")));
    assert_eq!(store.origin("textures/FACE"), Some(Origin::Mod("good")));
}

/// The rule resources of a mod, as the build writes them.
const RULES_A: &str = "data:modify { type = \"gate\", name = \"dance_monkey\", chance = 0.5 }\n";
const RULES_B: &str = "data:remove { type = \"gate\", name = \"milk_split\" }\n";

#[test]
fn the_rule_files_of_applied_mods_are_read_in_name_order() {
    let t = Tree::new("rules");
    t.base(&[("textures/FACE", "ktx2", b"base")], &[]);
    t.install_api(
        "tuner",
        5,
        &[
            ("rules/tuner/20-second", "luau", RULES_B.as_bytes()),
            ("rules/tuner/10-first", "luau", RULES_A.as_bytes()),
            ("textures/FACE", "ktx2", b"tuner"),
        ],
        &[],
    );
    t.install_api("quiet", 5, &[("textures/OK", "ktx2", b"quiet")], &[]);
    t.order("tuner\nquiet\n");
    let store = t.open();

    assert_eq!(ids(&store), ["tuner", "quiet"]);
    let rules = store.mod_rules();
    assert_eq!(rules.len(), 1, "a mod without rules has no entry");
    assert_eq!(rules[0].id, "tuner");
    let files: Vec<_> = rules[0].files.iter().map(|file| (file.name.as_str(), file.source.as_str())).collect();
    assert_eq!(files, [("tuner/10-first.luau", RULES_A), ("tuner/20-second.luau", RULES_B)]);
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
}

#[test]
fn rules_in_a_mod_with_an_old_api_or_misnamed_leave_the_mod_out() {
    let t = Tree::new("rules-refused");
    t.base(&[("textures/FACE", "ktx2", b"base")], &[]);
    t.install_api("old", 2, &[("rules/old/a", "luau", RULES_A.as_bytes())], &[]);
    t.install_api("alien", 5, &[("rules/other/a", "luau", RULES_A.as_bytes())], &[]);
    t.install_api("loud", 5, &[("rules/loud/Shout", "luau", RULES_A.as_bytes())], &[]);
    t.install_api("text", 5, &[("rules/text/a", "txt", RULES_A.as_bytes())], &[]);
    t.install_api("big", 5, &[("rules/big/a", "luau", &vec![b' '; 256 * 1024 + 1])], &[]);
    t.install_api("binary", 5, &[("rules/binary/a", "luau", &[0xff, 0xfe])], &[]);
    t.install_api("fine", 5, &[("rules/fine/a", "luau", RULES_A.as_bytes())], &[]);
    t.order("old\nalien\nloud\ntext\nbig\nbinary\nfine\n");
    let store = t.open();

    assert_eq!(ids(&store), ["fine"]);
    assert_eq!(store.warnings().len(), 6, "{:?}", store.warnings());
    assert_eq!(store.mod_rules().len(), 1);
}

#[test]
fn the_rules_fingerprint_tells_the_applied_rules_apart() {
    let t = Tree::new("fingerprint");
    t.base(&[("textures/FACE", "ktx2", b"base")], &[]);
    t.install_api("tuner", 5, &[("rules/tuner/a", "luau", RULES_A.as_bytes())], &[]);
    t.install_api("other", 5, &[("rules/other/a", "luau", RULES_B.as_bytes())], &[]);
    t.install_api("plain", 5, &[("textures/OK", "ktx2", b"plain")], &[]);
    t.order("plain\n");
    assert_eq!(t.open().rules_fingerprint(), None);
    t.order("tuner\n");
    let tuner = t.open().rules_fingerprint().expect("a fingerprint");
    t.order("tuner\nplain\n");
    assert_eq!(t.open().rules_fingerprint().as_deref(), Some(tuner.as_str()), "a mod without rules adds nothing");
    t.order("other\n");
    assert_ne!(t.open().rules_fingerprint().as_deref(), Some(tuner.as_str()));
    t.order("tuner\nother\n");
    let both = t.open().rules_fingerprint();
    t.order("other\ntuner\n");
    assert_ne!(both, t.open().rules_fingerprint(), "the order is part of the rules");
}

#[test]
fn leaving_a_mod_out_leaves_its_dependents_out_too() {
    let t = Tree::new("without");
    t.base(&[("textures/FACE", "ktx2", b"base")], &[]);
    t.install_api("root", 5, &[("rules/root/a", "luau", RULES_A.as_bytes())], &[]);
    t.install_api("leaf", 5, &[("rules/leaf/a", "luau", RULES_B.as_bytes())], &[]);
    t.install_api("free", 5, &[("rules/free/a", "luau", RULES_B.as_bytes())], &[]);
    for (id, text) in [("leaf", "[[requires]]\nid = \"root\"\n")] {
        for dir in [t.built(id), t.mods().join(id)] {
            let path = dir.join("mod.toml");
            let old = std::fs::read_to_string(&path).expect("read mod.toml");
            std::fs::write(&path, format!("{old}{text}")).expect("write mod.toml");
        }
    }
    // The source hash covers `mod.toml`, so the record is rewritten for the edited source.
    let mut record = BuildRecord::read(&t.built("leaf")).expect("read build.toml");
    record.sources[0].blake3 = hash_file(&t.mods().join("leaf").join("mod.toml")).expect("hash");
    record.write(&t.built("leaf")).expect("write build.toml");
    t.order("root\nleaf\nfree\n");
    let store = t.open();
    assert_eq!(ids(&store), ["root", "leaf", "free"], "{:?}", store.warnings());

    let reduced = store.without_mods(&[("root", "its rules are wrong")]).expect("reopen");
    assert_eq!(ids(&reduced), ["free"]);
    assert_eq!(reduced.mod_rules().len(), 1);
    let warnings = reduced.warnings();
    assert!(warnings.iter().any(|warning| warning == "mod `root` ignored: its rules are wrong"), "{warnings:?}");
    assert!(
        warnings.iter().any(|warning| warning.contains("`leaf`") && warning.contains("requires `root`")),
        "{warnings:?}"
    );
}

#[test]
fn broken_layer_manifest_ignores_only_that_mod() {
    let t = Tree::new("broken");
    t.base(&[("textures/FACE", "ktx2", b"base")], &[]);
    for id in ["garbage", "unsafe", "dupe", "format2", "good"] {
        t.install(id, &[("textures/OK", "ktx2", id.as_bytes())], &[]);
    }
    let write = |id: &str, text: String| std::fs::write(t.built(id).join("content.toml"), text).expect("write");
    write("garbage", "this is = not [toml".to_owned());
    let entry = |logical: &str, file: &str| {
        format!("\n[[resources]]\nlogical = \"{logical}\"\nfile = \"{file}\"\nblake3 = \"{ZERO}\"\n")
    };
    let head = "format = 2\nimporter = \"0.1.0\"\nsource = []\ncursors = []\n";
    write("unsafe", format!("{head}{}", entry("../evil", "../evil.glb")));
    write(
        "dupe",
        format!("{head}{}{}", entry("textures/A", "textures/A.ktx2"), entry("textures/a", "textures/a.ktx2")),
    );
    write("format2", head.replace("format = 2", "format = 1"));
    t.order("garbage\nunsafe\ndupe\nformat2\ngood\n");
    let store = t.open();

    assert_eq!(ids(&store), ["good"]);
    assert_eq!(store.warnings().len(), 4, "{:?}", store.warnings());
    assert_eq!(store.origin("textures/OK"), Some(Origin::Mod("good")));
    assert_eq!(store.origin("textures/A"), None, "nothing of a rejected layer is applied");
}

#[test]
fn layer_resource_missing_on_disk_fails_only_when_loaded() {
    let t = Tree::new("missing-file");
    t.base(&[("textures/FACE", "ktx2", b"base")], &[]);
    t.install("m", &[("textures/FACE", "ktx2", b"mod")], &[]);
    t.order("m");
    std::fs::remove_file(t.built("m").join("textures/FACE.ktx2")).expect("remove layer file");
    let store = t.open();

    assert_eq!(ids(&store), ["m"]);
    assert!(store.warnings().is_empty());
    let err = store.read_bytes("textures/FACE", "ktx2").expect_err("file is gone");
    assert!(matches!(err, ContentError::Io(_)), "{err}");
}

#[test]
fn zip_source_freshness_hashes_the_zip() {
    let t = Tree::new("zip");
    t.base(&[("textures/FACE", "ktx2", b"base")], &[]);
    t.install("z", &[("textures/FACE", "ktx2", b"mod")], &[]);
    std::fs::remove_dir_all(t.mods().join("z")).expect("drop folder source");
    let zip = t.mods().join("z.zip");
    std::fs::write(&zip, b"PK-not-really-a-zip-but-hashed-as-bytes").expect("write zip");
    let record = BuildRecord {
        api: openosaka_content::BUILD_API,
        importer: "0.1.0".to_owned(),
        sources: vec![SourceHash { path: "z.zip".to_owned(), blake3: hash_file(&zip).expect("hash zip") }],
        warnings: Vec::new(),
    };
    record.write(&t.built("z")).expect("write build.toml");
    t.order("z");

    assert!(record.is_fresh(&zip).expect("fresh check"));
    assert_eq!(BuildRecord::read(&t.built("z")).expect("read back"), record);
    assert_eq!(ids(&t.open()), ["z"]);

    let mut bytes = std::fs::read(&zip).expect("read zip");
    bytes[5] ^= 0x10;
    std::fs::write(&zip, bytes).expect("alter zip");
    assert!(!record.is_fresh(&zip).expect("stale check"));
    let store = t.open();
    assert!(store.mods().is_empty());
    assert!(store.warnings()[0].contains("openosaka mod build z"), "{:?}", store.warnings());
}

#[test]
fn no_mods_dir_means_base_only() {
    let t = Tree::new("none");
    t.base(&[("models/OSAKA", "glb", b"base")], &[]);
    let store = t.open();

    assert!(store.mods().is_empty());
    assert!(store.warnings().is_empty());
    assert_eq!(store.roots(), [t.content().join("base")]);
    assert_eq!(store.origin("models/OSAKA"), Some(Origin::Base));
    assert_eq!(store.list_prefix("models/"), ["models/OSAKA"]);

    // A mods dir without order.txt, and an explicit mods dir that does not exist, are base only too.
    std::fs::create_dir_all(t.mods()).expect("create mods");
    assert!(t.open().mods().is_empty());
    let other = ContentStore::open_with_mods(&t.content(), &t.root.join("elsewhere")).expect("open");
    assert!(other.mods().is_empty() && other.warnings().is_empty());
}

#[test]
fn open_before_applies_only_earlier_layers() {
    let t = Tree::new("before");
    t.base(&[("textures/FACE", "ktx2", b"base")], &[]);
    for id in ["a", "b", "c"] {
        t.install(id, &[("textures/FACE", "ktx2", id.as_bytes())], &[]);
    }
    t.order("a\nb\nc\n");
    std::fs::write(t.mods().join("b/mod.toml"), "changed").expect("make b stale");

    let upto_b = ContentStore::open_before(&t.content(), &t.mods(), "b").expect("open before b");
    assert_eq!(ids(&upto_b), ["a"]);
    assert!(upto_b.warnings().is_empty(), "{:?}", upto_b.warnings());
    assert_eq!(upto_b.origin("textures/FACE"), Some(Origin::Mod("a")));

    let first = ContentStore::open_before(&t.content(), &t.mods(), "a").expect("open before a");
    assert!(first.mods().is_empty());
    assert_eq!(first.origin("textures/FACE"), Some(Origin::Base));

    // An id that is not in order.txt yet (the mod being installed) sees every listed layer, stale ones excluded.
    let all = ContentStore::open_before(&t.content(), &t.mods(), "new").expect("open before new");
    assert_eq!(ids(&all), ["a", "c"]);
    assert_eq!(all.warnings().len(), 1);
}

#[test]
fn base_only_drops_every_layer_and_keeps_the_mods_directory() {
    let t = Tree::new("base-only");
    t.base(&[("textures/FACE", "ktx2", b"base-face")], &[]);
    t.install("a", &[("textures/FACE", "ktx2", b"a-face")], &[]);
    t.order("a\nmissing\n");
    let store = t.open();
    assert_eq!(ids(&store), ["a"]);
    assert_eq!(store.warnings().len(), 1);

    let base = store.base_only().expect("base only");
    assert!(base.mods().is_empty());
    assert!(base.warnings().is_empty(), "{:?}", base.warnings());
    assert_eq!(base.roots(), [t.content().join("base")]);
    assert_eq!(base.mods_dir(), store.mods_dir());
    assert_eq!(base.origin("textures/FACE"), Some(Origin::Base));
    assert_eq!(base.read_bytes("textures/FACE", "ktx2").expect("face"), b"base-face");
}

#[test]
fn utf8_bom_in_order_txt_does_not_drop_the_first_mod() {
    let t = Tree::new("order-bom");
    t.base(&[("textures/FACE", "ktx2", b"base")], &[]);
    t.install("a", &[("textures/FACE", "ktx2", b"a")], &[]);
    t.install("b", &[("textures/FACE", "ktx2", b"b")], &[]);
    t.order("\u{feff}a\r\nb\r\n");
    let store = t.open();
    assert_eq!(ids(&store), ["a", "b"]);
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    // A BOM before a comment line is harmless too.
    t.order("\u{feff}# order\na\n");
    assert_eq!(ids(&t.open()), ["a"]);
}

#[test]
fn a_mods_patch_makes_it_the_origin_of_the_model() {
    let t = Tree::new("model-origin");
    t.base(&[("models/ROOM", "glb", b"base-room"), ("models/CHAIR", "glb", b"base-chair")], &[]);
    t.install("a", &[("models/ROOM.meshes", "glb", b"patch")], &[]);
    t.install("b", &[("models/CHAIR.materials", "glb", b"patch"), ("models/CHAIR", "glb", b"b-chair")], &[]);
    t.install("c", &[("models/CHAIR.meshes", "glb", b"patch")], &[]);
    t.order("a\nb\nc\n");
    let store = t.open();

    // `origin` follows the file the name resolves to; a patch does not move it.
    assert_eq!(store.origin("models/ROOM"), Some(Origin::Base));
    assert_eq!(store.model_origin("models/ROOM"), Some(Origin::Mod("a")), "the patch of `a` changes the meshes");
    assert_eq!(store.model_origin("Models/room"), Some(Origin::Mod("a")), "any spelling");
    // The replacement of `b` discards the patch of a lower layer; the patch of `c` above it counts.
    assert_eq!(store.model_origin("models/CHAIR"), Some(Origin::Mod("c")));
    assert_eq!(store.model_origin("models/NOPE"), None);
}

#[test]
fn mod_named_base_has_distinct_resource_and_model_origins() {
    let t = Tree::new("mod-named-base");
    t.base(
        &[
            ("models/UNTOUCHED", "glb", b"base"),
            ("models/PATCHED", "glb", b"base"),
            ("models/REPLACED", "glb", b"base"),
            ("textures/BASE_ONLY", "ktx2", b"base"),
        ],
        &[],
    );
    t.install("base", &[("models/PATCHED.meshes", "glb", b"patch"), ("models/REPLACED", "glb", b"mod")], &[]);
    t.order("base");
    let store = t.open();
    assert_eq!(ids(&store), ["base"]);
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    assert_eq!(store.origin("textures/BASE_ONLY"), Some(Origin::Base));
    assert_eq!(store.model_origin("models/UNTOUCHED"), Some(Origin::Base));
    assert_eq!(store.origin("models/PATCHED"), Some(Origin::Base));
    assert_eq!(store.model_origin("models/PATCHED"), Some(Origin::Mod("base")));
    assert_eq!(store.origin("models/REPLACED"), Some(Origin::Mod("base")));
    assert_eq!(store.model_origin("models/REPLACED"), Some(Origin::Mod("base")));
    assert_eq!(Origin::<&str>::Base.to_string(), "base");
    assert_eq!(Origin::Mod("base").to_string(), "base");
}
