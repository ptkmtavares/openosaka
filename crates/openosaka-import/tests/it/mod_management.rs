//! Installed mod ordering and recovery without original game content.
use crate::support::mod_inputs::Img;
use crate::support::modpack::{mod_toml, stored};
use openosaka_content::{ContentStore, Origin};
use openosaka_import::modpack::{self, ModState, RelativeOrder};
use std::fs;
use std::path::Path;

fn source(root: &Path, id: &str) -> std::path::PathBuf {
    let path = root.join(id);
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("mod.toml"), mod_toml(id)).unwrap();
    path
}

#[test]
fn mod_management_preserves_order_text_and_recovers_removed_sources() {
    let root = openosaka_testkit::Scratch::new("management-order");
    let mods = root.join("mods");
    fs::create_dir_all(&mods).unwrap();
    source(&mods, "a");
    source(&mods, "b");
    let order = mods.join("order.txt");
    fs::write(&order, "\u{feff}# header\r\na\r\ninvalid id\r\nb\r\na\r\n").unwrap();
    assert!(modpack::move_mod(&mods, "a", RelativeOrder::After("b")).unwrap());
    assert_eq!(fs::read_to_string(&order).unwrap(), "\u{feff}# header\r\ninvalid id\r\nb\r\na\r\n");
    let unchanged = fs::read(&order).unwrap();
    assert!(!modpack::move_mod(&mods, "a", RelativeOrder::After("b")).unwrap());
    assert_eq!(fs::read(&order).unwrap(), unchanged);
    assert!(modpack::set_enabled(&mods, "a", false).unwrap());
    assert!(modpack::set_enabled(&mods, "a", true).unwrap());
    let report = modpack::remove(&mods, "a").unwrap();
    assert_eq!(fs::read_to_string(report.previous_source.join("mod.toml")).unwrap(), mod_toml("a"));
    assert!(!mods.join("a").exists());
    assert_eq!(fs::read_to_string(order).unwrap(), "\u{feff}# header\r\ninvalid id\r\nb\r\n");
}

#[test]
fn mod_management_does_not_write_an_oversized_or_invalid_order() {
    use std::io::Write;

    let root = openosaka_testkit::Scratch::new("management-order-limit");
    let mods = root.join("mods");
    fs::create_dir_all(&mods).unwrap();
    source(&mods, "a");
    let order = mods.join("order.txt");
    let limit = openosaka_content::MAX_ORDER_BYTES;
    fs::write(&order, vec![b'#'; limit as usize]).unwrap();
    let error = modpack::set_enabled(&mods, "a", true).unwrap_err();
    assert!(error.to_string().contains("exceeds the"), "{error}");
    assert_eq!(fs::metadata(&order).unwrap().len(), limit);
    fs::OpenOptions::new().append(true).open(&order).unwrap().write_all(b"#").unwrap();
    let error = modpack::set_enabled(&mods, "a", true).unwrap_err();
    assert!(error.to_string().contains("exceeds the"), "{error}");
    assert_eq!(fs::metadata(&order).unwrap().len(), limit + 1);
    fs::write(&order, [0xff]).unwrap();
    assert!(modpack::set_enabled(&mods, "a", true).is_err());
    assert_eq!(fs::read(&order).unwrap(), [0xff]);
}

#[test]
fn mod_management_busy_and_disabled_are_visible() {
    let root = openosaka_testkit::Scratch::new("management-lock");
    let mods = root.join("mods");
    fs::create_dir_all(&mods).unwrap();
    source(&mods, "a");
    let writer = openosaka_import::ContentWriter::new(&root.join("base")).unwrap();
    writer.finish(Vec::new(), Vec::new()).unwrap();
    let report = modpack::list(&root, &mods).unwrap();
    assert_eq!(report.mods[0].state, ModState::Disabled);
    let lock = fs::OpenOptions::new().write(true).create(true).truncate(false).open(mods.join(".lock")).unwrap();
    lock.try_lock().unwrap();
    assert!(modpack::set_enabled(&mods, "a", true).unwrap_err().to_string().contains("busy"));
    assert!(!mods.join("order.txt").exists());
}

#[test]
fn mod_management_update_and_failed_remove_preserve_the_previous_data() {
    let root = openosaka_testkit::Scratch::new("management-recovery");
    let mods = root.join("mods");
    openosaka_import::ContentWriter::new(&root.join("base")).unwrap().finish(Vec::new(), Vec::new()).unwrap();
    let old = source(&root.join("first"), "a");
    fs::write(old.join("README.txt"), "old").unwrap();
    modpack::add(&root, &mods, &old).unwrap();
    let new = source(&root.join("second"), "a");
    fs::write(new.join("README.txt"), "new").unwrap();
    let updated = modpack::update(&root, &mods, &new).unwrap();
    assert_eq!(fs::read_to_string(updated.previous_source.join("README.txt")).unwrap(), "old");
    assert_eq!(fs::read_to_string(mods.join("a/README.txt")).unwrap(), "new");
    let order = fs::read(mods.join("order.txt")).unwrap();
    // Occupy every stage name the order write can take, so that write fails after the mod was set aside.
    let stages: Vec<_> = (0..64)
        .map(|n| {
            let stage = mods.join(format!(".order.txt.{}.{n}.stage", std::process::id()));
            fs::create_dir(&stage).unwrap();
            stage
        })
        .collect();
    assert!(modpack::remove(&mods, "a").is_err());
    assert_eq!(fs::read(mods.join("order.txt")).unwrap(), order);
    assert_eq!(fs::read_to_string(mods.join("a/README.txt")).unwrap(), "new");
    assert!(mods.join(".built/a/build.toml").is_file());
    for stage in stages {
        fs::remove_dir(stage).unwrap();
    }
    let removed = modpack::remove(&mods, "a").unwrap();
    assert_eq!(fs::read_to_string(removed.previous_source.join("README.txt")).unwrap(), "new");
}

#[test]
fn mod_management_texture_priority_and_zip_update() {
    let root = openosaka_testkit::Scratch::new("management-texture-priority");
    let mods = root.join("mods");
    openosaka_import::ContentWriter::new(&root.join("base")).unwrap().finish(Vec::new(), Vec::new()).unwrap();
    let red = Img::from_fn(4, 4, png::ColorType::Rgba, |_, _| [255, 0, 0, 255]).png();
    let blue = Img::from_fn(4, 4, png::ColorType::Rgba, |_, _| [0, 0, 255, 255]).png();
    let green = Img::from_fn(4, 4, png::ColorType::Rgba, |_, _| [0, 255, 0, 255]).png();
    let a = source(&root.join("input"), "a");
    let b = source(&root.join("input"), "b");
    for (path, pixels) in [(&a, &red), (&b, &blue)] {
        fs::create_dir(path.join("textures")).unwrap();
        fs::write(path.join("textures/shared.png"), pixels).unwrap();
        modpack::add(&root, &mods, path).unwrap();
    }
    let effective = |expected: &str| {
        let store = ContentStore::open_with_mods(&root, &mods).unwrap();
        assert_eq!(store.origin("textures/shared"), Some(Origin::Mod(expected)), "{:?}", store.warnings());
        store.read_bytes("textures/shared", "ktx2").unwrap()
    };
    let blue_built = effective("b");
    assert!(modpack::move_mod(&mods, "b", RelativeOrder::Before("a")).unwrap());
    let red_built = effective("a");
    assert_ne!(red_built, blue_built);
    assert!(modpack::set_enabled(&mods, "a", false).unwrap());
    assert_eq!(effective("b"), blue_built);
    let listed = modpack::list(&root, &mods).unwrap();
    assert_eq!(listed.mods.iter().find(|entry| entry.id == "a").unwrap().state, ModState::Disabled);
    assert!(modpack::set_enabled(&mods, "a", true).unwrap());
    assert_eq!(effective("a"), red_built);

    let order = fs::read(mods.join("order.txt")).unwrap();
    let zip = root.join("replacement.zip");
    let manifest = mod_toml("a");
    stored(&zip, &[("mod.toml", manifest.as_bytes()), ("textures/shared.png", &green)]);
    let report = modpack::update(&root, &mods, &zip).unwrap();
    assert_eq!(fs::read(report.previous_source.join("textures/shared.png")).unwrap(), red);
    assert!(mods.join("a.zip").is_file());
    assert!(!mods.join("a").exists());
    assert_eq!(fs::read(mods.join("order.txt")).unwrap(), order);
    let green_built = effective("a");
    assert_ne!(green_built, red_built);
    assert_ne!(green_built, blue_built);

    let invalid = root.join("invalid.zip");
    stored(&invalid, &[("mod.toml", manifest.as_bytes()), ("textures/shared.png", b"invalid PNG")]);
    assert!(modpack::update(&root, &mods, &invalid).is_err());
    assert_eq!(fs::read(mods.join("order.txt")).unwrap(), order);
    assert_eq!(effective("a"), green_built);
    assert_eq!(fs::read(mods.join("a.zip")).unwrap(), fs::read(zip).unwrap());
}
