use crate::common::pristine;
use openosaka_formats::parse_clipper;
use openosaka_formats::pe_resource::{cursor, startup_bitmap};
use openosaka_import::{ContentWriter, import_ui};

fn game_files() -> (Vec<u8>, Vec<u8>) {
    let exe = std::fs::read(pristine().join("tsu_han.exe")).expect("exe");
    let pack = std::fs::read(pristine().join("clipper/clipper00.bin")).expect("clipper pack");
    (exe, pack)
}

/// Imports into a fresh temp dir; returns (dir, cursor entries).
fn run(tag: &str) -> (std::path::PathBuf, Vec<openosaka_import::CursorEntry>) {
    let dir = std::env::temp_dir().join(format!("openosaka-import-ui-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (exe, pack) = game_files();
    let mut writer = ContentWriter::new(&dir).expect("writer");
    let entries = import_ui(&exe, &pack, &mut writer).expect("import_ui");
    (dir, entries)
}

/// (format, level count, level-0 bytes) of a KTX2 file.
fn level0(path: &std::path::Path) -> (Option<ktx2::Format>, usize, Vec<u8>) {
    let bytes = std::fs::read(path).expect("read ktx2");
    let reader = ktx2::Reader::new(&bytes).expect("ktx2 opens");
    let header = reader.header();
    let level = reader.levels().next().expect("level 0");
    let data = zstd::bulk::decompress(level.data, level.uncompressed_byte_length as usize).expect("zstd");
    (header.format, reader.levels().count(), data)
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn cursors_are_lossless_with_hotspot() {
    let (dir, entries) = run("cursors");
    let (exe, _) = game_files();
    for (name, group) in [("cursor_move", 138), ("cursor_rotate", 139), ("cursor_pay", 141)] {
        let source = cursor(&exe, group).expect("cursor");
        let logical = format!("ui/{name}");
        let entry = entries.iter().find(|e| e.logical == logical).expect("entry");
        assert_eq!(entry.hotspot, [15, 15]);
        assert_eq!((source.image.width, source.image.height), (32, 32));
        let (format, levels, data) = level0(&dir.join(format!("{logical}.ktx2")));
        assert_eq!(format, Some(ktx2::Format::R8G8B8A8_UNORM));
        assert_eq!(levels, 1);
        assert_eq!(data, source.image.rgba);
    }
    assert_eq!(entries.len(), 3);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn splash_is_lossless() {
    let (dir, _) = run("splash");
    let (exe, _) = game_files();
    let source = startup_bitmap(&exe).expect("splash");
    let (format, levels, data) = level0(&dir.join("ui/splash.ktx2"));
    assert_eq!(format, Some(ktx2::Format::R8G8B8A8_UNORM));
    assert_eq!(levels, 1);
    assert_eq!(data, source.rgba);
}

#[test]
#[ignore = "needs the original game (OPENOSAKA_ORIGINAL)"]
fn clip_masks_reproduce_rows() {
    let (dir, _) = run("clip");
    let (_, pack) = game_files();
    for size in [640u32, 800, 1200] {
        let source = parse_clipper(&pack, (size, size)).expect("parse");
        let (format, levels, data) = level0(&dir.join(format!("ui/clip_{size}.ktx2")));
        assert_eq!(format, Some(ktx2::Format::R8_UNORM));
        assert_eq!(levels, 1);
        let (w, h) = (source.width as usize, source.height as usize);
        assert_eq!(data.len(), w * h);
        assert_eq!(source.rows().len(), h);
        for (y, expected) in source.rows().iter().enumerate() {
            let row = &data[y * w..(y + 1) * w];
            assert!(row.iter().all(|&v| v == 0 || v == 255));
            let mut runs = Vec::new();
            let mut start = None;
            for (x, &v) in row.iter().enumerate() {
                match (v == 255, start) {
                    (true, None) => start = Some(x as u32),
                    (false, Some(s)) => {
                        runs.push((s, x as u32));
                        start = None;
                    }
                    _ => {}
                }
            }
            if let Some(s) = start {
                runs.push((s, w as u32));
            }
            assert_eq!(&runs, expected, "row {y} of {size}");
        }
    }
}
