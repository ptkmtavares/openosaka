use openosaka_import::{ContentManifest, ContentWriter, CursorEntry, ImportError, SourceFile};
use openosaka_testkit::Scratch;

#[test]
fn writer_rejects_duplicate_logical_name() {
    let t = Scratch::new("manifest-dup");
    let mut w = ContentWriter::new(&t).unwrap();
    w.put("textures/A", "ktx2", b"1").unwrap();
    assert!(matches!(w.put("textures/A", "ktx2", b"2"), Err(ImportError::Contract(_))));
    // Case-insensitive filesystems would overwrite the first file.
    assert!(matches!(w.put("textures/a", "ktx2", b"3"), Err(ImportError::Contract(_))));
    assert_eq!(std::fs::read(t.join("textures/A.ktx2")).unwrap(), b"1");
}

#[test]
fn writer_rejects_bad_logical_names() {
    let t = Scratch::new("manifest-bad");
    let mut w = ContentWriter::new(&t).unwrap();
    for bad in ["", "/abs", "a/../b", "..", "a\\b", "a//b", "a/./b", "."] {
        assert!(matches!(w.put(bad, "bin", b"x"), Err(ImportError::Contract(_))), "{bad:?}");
    }
}

#[test]
fn manifest_lists_resources_sorted_by_logical_name() {
    let t = Scratch::new("manifest-sorted");
    let mut w = ContentWriter::new(&t).unwrap();
    w.put("models/B", "glb", b"bb").unwrap();
    w.put("audio/Z", "opus", b"z").unwrap();
    w.put("models/A", "glb", b"aa").unwrap();
    let m = w.finish(vec![SourceFile { path: "x.pak".into(), blake3: "00".into() }], vec![]).unwrap();
    let names: Vec<_> = m.resources.iter().map(|r| r.logical.as_str()).collect();
    assert_eq!(names, ["audio/Z", "models/A", "models/B"]);
    assert_eq!(m.format, openosaka_content::CONTENT_FORMAT);
    assert_eq!(m.resources[1].file, "models/A.glb");
    assert_eq!(m.resources[1].blake3, blake3::hash(b"aa").to_hex().to_string());
    assert_eq!(std::fs::read(t.join("models/A.glb")).unwrap(), b"aa");
    let on_disk: ContentManifest = toml::from_str(&std::fs::read_to_string(t.join("content.toml")).unwrap()).unwrap();
    assert_eq!(on_disk, m);
}

#[test]
fn manifest_round_trips_through_toml() {
    let t = Scratch::new("manifest-rt");
    let mut w = ContentWriter::new(&t).unwrap();
    w.put("textures/A", "ktx2", b"t").unwrap();
    let m = w
        .finish(
            vec![SourceFile { path: "a".into(), blake3: "ab".into() }],
            vec![CursorEntry { logical: "cursors/C".into(), hotspot: [3, 4] }],
        )
        .unwrap();
    let back: ContentManifest = toml::from_str(&toml::to_string(&m).unwrap()).unwrap();
    assert_eq!(back, m);
}
