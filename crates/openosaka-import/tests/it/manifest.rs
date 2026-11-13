use openosaka_import::{ContentManifest, ContentWriter, CursorEntry, ImportError, SourceFile};
use std::path::PathBuf;

struct Tmp(PathBuf);
impl Tmp {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("openosaka-import-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        Self(p)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn writer_rejects_duplicate_logical_name() {
    let t = Tmp::new("dup");
    let mut w = ContentWriter::new(&t.0).unwrap();
    w.put("textures/A", "ktx2", b"1").unwrap();
    assert!(matches!(w.put("textures/A", "ktx2", b"2"), Err(ImportError::Contract(_))));
    // Case-insensitive filesystems would overwrite the first file.
    assert!(matches!(w.put("textures/a", "ktx2", b"3"), Err(ImportError::Contract(_))));
    assert_eq!(std::fs::read(t.0.join("textures/A.ktx2")).unwrap(), b"1");
}

#[test]
fn writer_rejects_bad_logical_names() {
    let t = Tmp::new("bad");
    let mut w = ContentWriter::new(&t.0).unwrap();
    for bad in ["", "/abs", "a/../b", "..", "a\\b", "a//b", "a/./b", "."] {
        assert!(matches!(w.put(bad, "bin", b"x"), Err(ImportError::Contract(_))), "{bad:?}");
    }
}

#[test]
fn manifest_lists_resources_sorted_by_logical_name() {
    let t = Tmp::new("sorted");
    let mut w = ContentWriter::new(&t.0).unwrap();
    w.put("models/B", "glb", b"bb").unwrap();
    w.put("audio/Z", "opus", b"z").unwrap();
    w.put("models/A", "glb", b"aa").unwrap();
    let m = w.finish(vec![SourceFile { path: "x.pak".into(), blake3: "00".into() }], vec![]).unwrap();
    let names: Vec<_> = m.resources.iter().map(|r| r.logical.as_str()).collect();
    assert_eq!(names, ["audio/Z", "models/A", "models/B"]);
    assert_eq!(m.format, 1);
    assert_eq!(m.resources[1].file, "models/A.glb");
    assert_eq!(m.resources[1].blake3, blake3::hash(b"aa").to_hex().to_string());
    assert_eq!(std::fs::read(t.0.join("models/A.glb")).unwrap(), b"aa");
    let on_disk: ContentManifest = toml::from_str(&std::fs::read_to_string(t.0.join("content.toml")).unwrap()).unwrap();
    assert_eq!(on_disk, m);
}

#[test]
fn manifest_round_trips_through_toml() {
    let t = Tmp::new("rt");
    let mut w = ContentWriter::new(&t.0).unwrap();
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
