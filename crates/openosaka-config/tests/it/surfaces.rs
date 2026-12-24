use std::fs;
use std::path::Path;

use openosaka_config::{Binding, Change, Mode, Overrides, Scope, Settings, keys, locate, parse};
use openosaka_testkit::Scratch;

fn base() -> &'static Path {
    Path::new("/cfg")
}

fn binding(text: &str) -> Option<Binding> {
    Binding::parse(text).unwrap()
}

const MIDDLE_BUT_NOT_ON_THE_WALLPAPER: &str =
    "[controls]\ncamera_key = \"mouse:middle\"\n[wallpaper.controls]\ncamera_key = \"off\"\n";

/// A frontend's table gives a shared key that frontend's own value; the other frontend and the tools that serve none
/// read the shared one, whatever order the tables are in the file.
#[test]
fn a_frontends_table_changes_only_that_frontend() {
    let reordered = "[wallpaper.controls]\ncamera_key = \"off\"\n[controls]\ncamera_key = \"mouse:middle\"\n";
    for text in [MIDDLE_BUT_NOT_ON_THE_WALLPAPER, reordered] {
        for (surface, expected) in [
            (None, binding("mouse:middle")),
            (Some(Mode::Window), binding("mouse:middle")),
            (Some(Mode::Wallpaper), None),
        ] {
            assert_eq!(parse(text, base(), surface).unwrap().controls.camera, expected, "{surface:?} {text}");
        }
    }
}

/// `drag.camera_rotation` is shared, so the wallpaper can have its own value, and it switches the wallpaper's camera
/// binding; `drag.window_move` is the window's alone.
#[test]
fn camera_rotation_off_unbinds_the_camera_of_the_wallpaper_and_window_move_is_the_windows() {
    let text = "[drag]\ncamera_rotation = true\n[wallpaper.drag]\ncamera_rotation = false\n";
    for (surface, camera) in [(Mode::Window, binding("mouse:left")), (Mode::Wallpaper, None)] {
        let settings = parse(text, base(), Some(surface)).unwrap();
        assert_eq!(settings.wallpaper_controls().camera, camera, "{surface:?}");
        assert_eq!(settings.controls.camera, binding("mouse:left"), "{surface:?}: the binding itself is untouched");
    }
    let error = parse("[wallpaper.drag]\nwindow_move = false\n", base(), None).unwrap_err().to_string();
    assert!(
        error.starts_with("`wallpaper.drag.window_move`: `drag.window_move` is read by the window only"),
        "{error}"
    );
}

/// Each row is a table the file must refuse, with the start of the reason: a key that one frontend alone reads or the
/// installation shares has no value per frontend, and a table or key that does not exist is named.
#[test]
fn a_table_is_refused_when_its_key_is_not_shared_or_does_not_exist() {
    for (text, reason) in [
        (
            "[wallpaper.controls]\nexit_key = \"F1\"\n",
            "`wallpaper.controls.exit_key`: `controls.exit_key` is read by the window only",
        ),
        (
            "[window.wallpaper]\noutput = \"DP-1\"\n",
            "`window.wallpaper.output`: `wallpaper.output` is read by the wallpaper only",
        ),
        (
            "[window.paths]\ncontent = \"c\"\n",
            "`window.paths.content`: `paths.content` is one value for the whole installation",
        ),
        ("[wallpaper.nope]\nx = 1\n", "unknown section [wallpaper.nope]"),
        ("[wallpaper.controls]\nnope = 1\n", "unknown key `wallpaper.controls.nope`; keys of [wallpaper.controls]: "),
        ("[wallpaper]\ncontrols = 3\n", "unknown key `wallpaper.controls`; keys of [wallpaper]: "),
    ] {
        let error = parse(text, base(), None).unwrap_err().to_string();
        assert!(error.starts_with(reason), "{text:?}: {error}");
    }
}

/// A table that makes one frontend's settings invalid is refused for every frontend, naming the table, because the
/// other frontend would otherwise start and the first run of this one would fail.
#[test]
fn a_table_that_one_frontend_cannot_start_with_is_found_by_the_other() {
    // The camera on the wheel, which only the zoom may take.
    let text = "[wallpaper.controls]\ncamera_key = \"wheel\"\n";
    let own = parse(text, base(), Some(Mode::Wallpaper)).unwrap_err().to_string();
    assert!(own.contains("cannot be the wheel") && !own.contains("tables applied"), "{own}");
    for surface in [None, Some(Mode::Window)] {
        let other = parse(text, base(), surface).unwrap_err().to_string();
        assert!(
            other.starts_with("with the [wallpaper] tables applied: ") && other.contains("cannot be the wheel"),
            "{other}"
        );
    }
}

/// The wallpaper has no menu, so its camera may take the button the window opens its menu with; the window, which
/// reads the shared value, keeps refusing that button for the camera.
#[test]
fn a_frontend_only_compares_the_bindings_it_reads() {
    let on_the_menus_button = "[wallpaper.controls]\ncamera_key = \"mouse:right\"\n";
    for surface in [None, Some(Mode::Window), Some(Mode::Wallpaper)] {
        assert!(parse(on_the_menus_button, base(), surface).is_ok(), "{surface:?}");
    }
    // The window reads the shared value and cannot start with it, so the file is refused whichever frontend loads it.
    let shared = "[controls]\ncamera_key = \"mouse:right\"\n";
    assert!(parse(shared, base(), Some(Mode::Window)).unwrap_err().to_string().contains("must differ"));
    let error = parse(shared, base(), Some(Mode::Wallpaper)).unwrap_err().to_string();
    assert!(error.starts_with("with the [window] tables applied: ") && error.contains("must differ"), "{error}");
}

#[test]
fn names_say_whose_value_they_state() {
    let shared = locate("controls.camera_key").unwrap();
    assert_eq!((shared.mode, shared.name(), shared.table()), (None, "controls.camera_key".into(), "controls".into()));
    let own = locate("wallpaper.controls.camera_key").unwrap();
    assert_eq!(
        (own.mode, own.name(), own.table()),
        (Some(Mode::Wallpaper), "wallpaper.controls.camera_key".into(), "wallpaper.controls".into())
    );
    // `wallpaper.output` is a key of the wallpaper's own section, not a table of the wallpaper.
    assert_eq!(locate("wallpaper.output").unwrap().mode, None);
    for name in ["window.controls.exit_key", "wallpaper.wallpaper.output", "wallpaper.controls.nope", "nope.key"] {
        assert!(locate(name).is_err(), "{name}");
    }
}

/// `--set` reaches the frontend that runs; the other frontend's name is checked and left alone, and the shared name
/// applies to whichever runs.
#[test]
fn set_names_apply_to_the_running_frontend_only() {
    let set = |surface, names: &[&str]| {
        let overrides = Overrides {
            set: names.iter().map(|name| ((*name).to_owned(), "off".to_owned())).collect(),
            ..Overrides::default()
        };
        Settings { surface, ..Settings::default() }.with_overrides(&overrides).unwrap().controls
    };
    let both = ["wallpaper.controls.camera_key", "window.controls.zoom_key"];
    let wallpaper = set(Some(Mode::Wallpaper), &both);
    assert_eq!((wallpaper.camera, wallpaper.zoom), (None, binding("wheel")));
    let window = set(Some(Mode::Window), &both);
    assert_eq!((window.camera, window.zoom), (binding("mouse:left"), None));
    let shared = set(Some(Mode::Wallpaper), &["controls.camera_key"]);
    assert_eq!(shared.camera, None);
}

/// The writer keeps the file's tables: a change of the shared key reaches the frontend that has its own value there,
/// a change of a frontend's own value makes or edits its table, and a reset gives the shared value back.
#[test]
fn the_writer_changes_the_value_the_frontend_reads() {
    let scratch = Scratch::new("surfaces-write");
    let path = scratch.join("settings.toml");
    fs::write(&path, MIDDLE_BUT_NOT_ON_THE_WALLPAPER).unwrap();
    let camera = |surface| Settings::load(Some(&path), surface).unwrap().controls.camera;

    let on_wallpaper = Settings::load(Some(&path), Some(Mode::Wallpaper)).unwrap();
    on_wallpaper.update(&[Change::Set("controls.camera_key", "mouse:left")], &[]).unwrap();
    assert_eq!(
        (camera(Some(Mode::Wallpaper)), camera(Some(Mode::Window))),
        (binding("mouse:left"), binding("mouse:middle"))
    );

    let on_window = Settings::load(Some(&path), Some(Mode::Window)).unwrap();
    on_window.update(&[Change::Set("controls.camera_key", "ctrl+mouse:left")], &[]).unwrap();
    assert_eq!(
        (camera(Some(Mode::Wallpaper)), camera(Some(Mode::Window))),
        (binding("mouse:left"), binding("ctrl+mouse:left"))
    );

    let shared = Settings::load(Some(&path), None).unwrap();
    shared
        .update(
            &[Change::Set("wallpaper.controls.zoom_key", "off"), Change::Reset("wallpaper.controls.camera_key")],
            &[],
        )
        .unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("[wallpaper.controls]\nzoom_key = \"off\"\n") && !text.contains("camera_key = \"mouse:left\""),
        "{text}"
    );
    let wallpaper = Settings::load(Some(&path), Some(Mode::Wallpaper)).unwrap().controls;
    assert_eq!((wallpaper.camera, wallpaper.zoom), (binding("ctrl+mouse:left"), None));
}

/// The scopes of the registry are what the documentation promises: a section names who reads its keys, apart from the
/// few shared keys of `[controls]` and `[frame]` and the single window key of `[modern]`.
#[test]
fn every_key_has_the_scope_of_its_section_unless_it_is_listed() {
    for key in keys::keys() {
        let expected = match key.section() {
            // The wallpaper reads `window.clip` and `window.fullscreen` to know whether the window it hands over to can
            // start: one value for both.
            "window" if matches!(key.name, "window.clip" | "window.fullscreen") => Scope::Install,
            "window" => Scope::Window,
            "wallpaper" => Scope::Wallpaper,
            "paths" | "debug" => Scope::Install,
            _ => continue,
        };
        assert_eq!(key.scope, expected, "{}", key.name);
    }
    for (name, scope) in [
        ("app.mode", Scope::Install),
        ("app.tray", Scope::Shared),
        ("game.initialize", Scope::Install),
        ("game.speed", Scope::Shared),
        ("frame.present_mode", Scope::Window),
        ("frame.max_fps", Scope::Shared),
        ("modern.interpolation", Scope::Window),
        ("modern.smooth_lighting", Scope::Shared),
        ("modern.smooth_camera", Scope::Shared),
        ("controls.exit_key", Scope::Window),
        ("controls.camera_key", Scope::Shared),
        ("controls.zoom_invert", Scope::Shared),
    ] {
        assert_eq!(keys::key(name).unwrap().scope, scope, "{name}");
    }
}

/// The settings documentation has a `Scope` cell for every key, and it is the registry's: the table cannot drift from
/// what the code reads.
#[test]
fn the_documentation_states_the_scope_of_every_key() {
    let page = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/play/Settings.md");
    let text = fs::read_to_string(page).unwrap();
    let mut documented = std::collections::BTreeMap::new();
    for line in text.lines() {
        // | `section.key` | scope | default | meaning |, or two keys in the first cell: | `a.x`, `a.y` | scope | ...
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        let (Some(names), Some(scope)) = (cells.get(1), cells.get(2)) else { continue };
        if !matches!(*scope, "install" | "shared" | "window" | "wallpaper") {
            continue;
        }
        for name in names.split(',').filter_map(|name| name.trim().strip_prefix('`')?.strip_suffix('`')) {
            documented.insert(name, *scope);
        }
    }
    for name in documented.keys() {
        assert!(keys::key(name).is_some(), "documented key {name} is not in the registry");
    }
    for key in keys::keys() {
        assert_eq!(documented.get(key.name), Some(&key.scope.as_str()), "{}", key.name);
    }
}
