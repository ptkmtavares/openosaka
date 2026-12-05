//! Importing synthetic PE resources and clipper masks into the UI content layer.
use openosaka_import::{ContentWriter, import_ui};
use openosaka_testkit::Scratch;

fn put16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn synthetic_executable() -> Vec<u8> {
    let mut splash = vec![0; 48];
    put32(&mut splash, 0, 40);
    put32(&mut splash, 4, 2);
    put32(&mut splash, 8, 1);
    put16(&mut splash, 12, 1);
    put16(&mut splash, 14, 24);
    splash[40..46].copy_from_slice(&[0, 255, 0, 30, 20, 10]);

    let cursors: Vec<_> = (0..3u8)
        .map(|index| {
            let mut cursor = vec![0; 60];
            put16(&mut cursor, 0, u16::from(index) + 1);
            put16(&mut cursor, 2, 0);
            put32(&mut cursor, 4, 40);
            put32(&mut cursor, 8, 8);
            put32(&mut cursor, 12, 2);
            put16(&mut cursor, 18, 1);
            cursor[48..52].copy_from_slice(&[3 + index, 2, 1, 0]);
            cursor[52] = 0x80;
            cursor[56] = 0x40;
            cursor
        })
        .collect();
    let groups: Vec<_> = (0..3u16)
        .map(|index| {
            let mut group = vec![0; 20];
            put16(&mut group, 2, 2);
            put16(&mut group, 4, 1);
            put16(&mut group, 18, 7 + index);
            group
        })
        .collect();

    // Three resource types, seven resource ids, and one language per resource.
    let mut section = vec![0; 424];
    for (at, entries) in [(0, 3), (40, 3), (80, 1), (104, 3)] {
        put16(&mut section, at + 14, entries);
    }
    for (slot, id, target) in [
        (16, 1, 40),
        (24, 2, 80),
        (32, 12, 104),
        (56, 7, 144),
        (64, 8, 168),
        (72, 9, 192),
        (96, 146, 216),
        (120, 138, 240),
        (128, 139, 264),
        (136, 141, 288),
    ] {
        put32(&mut section, slot, id);
        put32(&mut section, slot + 4, 0x8000_0000 | target);
    }
    let payloads = [
        cursors[0].as_slice(),
        cursors[1].as_slice(),
        cursors[2].as_slice(),
        splash.as_slice(),
        groups[0].as_slice(),
        groups[1].as_slice(),
        groups[2].as_slice(),
    ];
    for (index, payload) in payloads.iter().enumerate() {
        let language = 144 + index * 24;
        let data = 312 + index * 16;
        put16(&mut section, language + 14, 1);
        put32(&mut section, language + 16, 0);
        put32(&mut section, language + 20, data as u32);
        let offset = section.len();
        put32(&mut section, data, 0x1000 + offset as u32);
        put32(&mut section, data + 4, payload.len() as u32);
        section.extend_from_slice(payload);
    }
    let mut pe = vec![0; 0x200];
    put32(&mut pe, 0x3c, 0x40);
    pe[0x40..0x44].copy_from_slice(b"PE\0\0");
    put16(&mut pe, 0x46, 1);
    put16(&mut pe, 0x54, 0xe0);
    put32(&mut pe, 0x40 + 24 + 96 + 16, 0x1000);
    let table = 0x40 + 24 + 0xe0;
    put32(&mut pe, table + 12, 0x1000);
    put32(&mut pe, table + 16, section.len() as u32);
    put32(&mut pe, table + 20, 0x200);
    pe.extend(section);
    pe
}

fn synthetic_clipper() -> Vec<u8> {
    let mut pack = Vec::new();
    for size in [640u32, 800, 1200] {
        let stride = size.div_ceil(4) * 4;
        let mut bmp = vec![0; (62 + stride * size) as usize];
        bmp[..2].copy_from_slice(b"BM");
        let len = bmp.len() as u32;
        put32(&mut bmp, 2, len);
        put32(&mut bmp, 10, 62);
        put32(&mut bmp, 14, 40);
        put32(&mut bmp, 18, size);
        put32(&mut bmp, 22, size);
        put16(&mut bmp, 26, 1);
        put16(&mut bmp, 28, 8);
        put32(&mut bmp, 46, 2);
        bmp[54..58].copy_from_slice(&[0, 255, 0, 0]);
        // The first two pixels of the top row are visible; the rest use the green key.
        let top = 62 + (stride * (size - 1)) as usize;
        bmp[top..top + 2].fill(1);
        pack.extend(bmp);
    }
    openosaka_import::original::decode_pack(&mut pack, openosaka_import::original::CLIPPER_KEY);
    pack
}

fn level0(path: &std::path::Path, format: ktx2::Format, size: (u32, u32)) -> Vec<u8> {
    let bytes = std::fs::read(path).expect("UI texture");
    let reader = ktx2::Reader::new(&bytes).expect("KTX2");
    let header = reader.header();
    assert_eq!(header.format, Some(format));
    assert_eq!((header.pixel_width, header.pixel_height, header.level_count), (size.0, size.1, 1));
    let level = reader.levels().next().expect("level");
    zstd::bulk::decompress(level.data, level.uncompressed_byte_length as usize).expect("decompress")
}

#[test]
fn synthetic_ui_preserves_pixels_hotspots_and_clip_masks() {
    let scratch = Scratch::new("synthetic-ui");
    let mut writer = ContentWriter::new(&scratch).expect("writer");
    let cursors = import_ui(&synthetic_executable(), &synthetic_clipper(), &mut writer).expect("import UI");
    for (entry, (name, hotspot, blue)) in
        cursors.iter().zip([("cursor_move", 1, 3), ("cursor_rotate", 2, 4), ("cursor_pay", 3, 5)])
    {
        assert_eq!(entry.logical, format!("ui/{name}"));
        assert_eq!(entry.hotspot, [hotspot, 0]);
        let pixels = level0(&scratch.join(format!("ui/{name}.ktx2")), ktx2::Format::R8G8B8A8_UNORM, (8, 1));
        let mut expected = [0, 0, 0, 255].repeat(8);
        expected[..8].copy_from_slice(&[1, 2, blue, 255, 0, 0, 0, 0]);
        assert_eq!(pixels, expected, "{name}");
    }
    assert_eq!(cursors.len(), 3);
    assert_eq!(
        level0(&scratch.join("ui/splash.ktx2"), ktx2::Format::R8G8B8A8_UNORM, (2, 1)),
        [0, 255, 0, 0, 10, 20, 30, 255]
    );
    for size in [640u32, 800, 1200] {
        let pixels = level0(&scratch.join(format!("ui/clip_{size}.ktx2")), ktx2::Format::R8_UNORM, (size, size));
        assert_eq!(&pixels[..2], &[255, 255]);
        assert!(pixels[2..].iter().all(|&pixel| pixel == 0), "clip {size}");
    }
}
