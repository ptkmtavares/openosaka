//! Project settings file, CLI primitives and the shared `Backend`/`Fit`/`Mode`/`Pacing` enums, used by every frontend.
//! The registry, parser, writer, presets, paths and CLI share the binding, option, scope, section, default and error
//! definitions in this crate. It depends on no other `openosaka-*` crate than `openosaka-core`.
//!
//! The file is TOML in sections (`[paths]`, `[app]`, `[game]`, `[window]`, `[display]`, `[interface]`, `[graphics]`,
//! `[color]`, `[frame]`, `[audio]`, `[modern]`, `[wallpaper]`, `[controls]`, `[drag]`, `[debug]`). Every setting is one
//! [`keys::Key`] of the registry in `keys` (one module per section): its name (`frame.present_mode`),
//! accepted values, default, documentation and the code that validates a value and moves
//! it between the file and [`Settings`]. The parser, the writer, `--set KEY=VALUE`, the generated default file
//! ([`default_settings_text`]) and the `config` commands all read that one table. Unknown sections, unknown keys,
//! duplicate keys and values of the wrong type are errors that name the key.
//!
//! `window.width` and `window.height` are set together or not at all. Relative `paths.*` values
//! resolve against the settings file's parent directory. `openosaka import` writes the original `tsu_han.cfg` values
//! into the keys; unset keys use the shipped defaults ([`DEFAULT_WINDOW_CONFIG`] and its neighbours).
//!
//! Precedence: defaults < file < the tables of the running frontend in the file (`[wallpaper.controls]`) < `--preset`
//! ([`presets`]: `default`, `original`, or `presets/NAME.toml` next to the
//! file, which may hold frontend tables too) < `--set` < `--content` ([`Overrides`]). Default file:
//! `$XDG_CONFIG_HOME/openosaka/settings.toml`, else `$HOME/.config/openosaka/settings.toml` (Windows:
//! `%APPDATA%/OpenOsaka/settings.toml`); an absent default file means defaults, an explicit `--config` file must
//! exist for [`Settings::load`]. [`Settings::load_or_create`] (the game and the wallpaper) first writes
//! [`default_settings_text`], every key commented out with its default, to a file that does not exist yet, and never
//! overwrites one.

mod binding;
mod defaults;
mod error;
pub mod keys;
mod mod_options;
mod names;
mod options;
mod paths;
pub mod presets;
pub mod reload;
mod scope;
mod sections;
mod settings;
mod write;

pub mod cli;
pub use binding::{Binding, BindingError, BoundKey, Modifier, Modifiers, MouseButton, Trigger};
pub use defaults::{
    DEFAULT_AUDIO, DEFAULT_BRIGHTNESS_PERCENT, DEFAULT_CAMERA_AUTO, DEFAULT_CONTRAST_PERCENT, DEFAULT_FIX_POSITION,
    DEFAULT_FRAME_LATENCY, DEFAULT_GAMMA_MILLI, DEFAULT_HIRAHIRA, DEFAULT_SATURATION_PERCENT, DEFAULT_SHARPEN_PERCENT,
    DEFAULT_TOPMOST, DEFAULT_WINDOW_CONFIG, InvalidWindowMode, LOGICAL_VIEWPORT_HEIGHT, MAX_RENDER_SCALE_MILLI,
    MAX_SHARPEN_PERCENT, MILLI, RENDER_SCALE_UNIT, WindowMode,
};
pub use error::{Expectation, SettingsError};
pub use keys::default_settings_text;
pub use options::{
    Antialiasing, Backend, CameraSensitivity, Fit, Fullscreen, Gpu, MenuKind, MenuMotion, MenuTheme, Mode, Pacing,
    PostAa, PresentMode, SplashSource, TextureCompression, UiScale, UpscaleFilter, VisualOptions,
};
pub use paths::{
    IS_WINDOWS, Persistence, REPORTS_DIR, SaveName, UserFolders, default_path, default_reports_dir, default_state_dir,
    host_env,
};
pub use presets::is_machine_key;
pub use scope::{Address, Scope, locate};
pub use sections::{
    AudioSettings, ColorSettings, ConditionAction, ControlSettings, DebugSettings, DragSettings, FrameSettings,
    GameSettings, GraphicsSettings, InterfaceSettings, MENU_NAVIGATION_KEYS, WallpaperSettings, WindowSettings,
    bindings_may_share, output_names, output_spec,
};
pub use settings::{Overrides, Settings, defined_keys, parse};
pub use write::{Change, Publication, Rejection, SettingsWriteError};

#[cfg(test)]
mod tests {
    //! The settings parser and its errors, the overrides, the first-run file, and the persistence and path rules.

    use super::*;
    use crate::cli::PersistenceArgs;
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    fn base() -> &'static Path {
        Path::new("/cfg dir")
    }

    /// The file as no frontend reads it: the shared values alone.
    fn parse(text: &str, base: &Path) -> Result<Settings, SettingsError> {
        crate::parse(text, base, None)
    }

    fn parsed(text: &str) -> Settings {
        parse(text, base()).unwrap()
    }

    fn refused(text: &str) -> String {
        parse(text, base()).unwrap_err().to_string()
    }

    #[test]
    fn splash_key_picks_a_keyword_or_a_png_path() {
        assert_eq!(parsed("").window.splash, SplashSource::Openosaka);
        for (text, expected) in [
            ("openosaka", SplashSource::Openosaka),
            ("original", SplashSource::Original),
            ("off", SplashSource::Off),
            ("art/mine@2x.png", SplashSource::Image(base().join("art/mine@2x.png"))),
            ("./original", SplashSource::Image(base().join("./original"))),
            ("/abs/splash.png", SplashSource::Image(PathBuf::from("/abs/splash.png"))),
        ] {
            assert_eq!(parsed(&format!("[window]\nsplash = \"{text}\"\n")).window.splash, expected, "{text}");
        }
        assert!(refused("[window]\nsplash = \"\"\n").starts_with("`window.splash` must be a non-empty string"));
        assert!(parse("[window]\nsplash = 3\n", base()).is_err());
    }

    #[test]
    fn gpu_key_picks_a_keyword_or_an_adapter_name() {
        assert_eq!(parsed("").graphics.gpu, Gpu::Auto);
        for (text, expected) in [
            ("auto", Gpu::Auto),
            ("high-performance", Gpu::HighPerformance),
            ("low-power", Gpu::LowPower),
            ("nvidia", Gpu::Named("nvidia".into())),
            ("Radeon RX 7900", Gpu::Named("Radeon RX 7900".into())),
            ("Auto", Gpu::Named("Auto".into())),
        ] {
            assert_eq!(parsed(&format!("[graphics]\ngpu = \"{text}\"\n")).graphics.gpu, expected, "{text}");
        }
        assert!(refused("[graphics]\ngpu = \"\"\n").starts_with("`graphics.gpu` must be a non-empty string"));
        assert!(parse("[graphics]\ngpu = 3\n", base()).is_err());
    }

    #[test]
    fn seed_key_is_optional_u32() {
        assert_eq!(parsed("").game.seed, None);
        assert_eq!(parsed("[game]\nseed = 4294967295\n").game.seed, Some(u32::MAX));
        for bad in ["seed = -1", "seed = 4294967296", "seed = \"abc\"", "seed = 1.5"] {
            assert!(parse(&format!("[game]\n{bad}\n"), base()).is_err(), "{bad:?}");
        }
        assert!(parse("[game]\nseed = 1\nseed = 2\n", base()).is_err());
    }

    #[test]
    fn speed_and_autobuy_keys_parse_and_reject() {
        let d = parsed("");
        assert_eq!(
            (d.game.speed_milli, d.controls.speed, d.game.autobuy, d.game.autobuy_windup_ms),
            (1000, Some(Binding::key(BoundKey::F9)), false, 5000)
        );
        assert!(d.interpolation && !parsed("[modern]\ninterpolation = false\n").interpolation);
        assert!(parse("[modern]\ninterpolation = \"maybe\"\n", base()).is_err());
        let s = parsed(
            "[game]\nspeed = 1.5\nspeed_presets = [0.5, 3, 10000]\nautobuy = true\nautobuy_windup_ms = 0\n[controls]\nspeed_key = \"q\"\n",
        );
        assert_eq!(
            (s.game.speed_milli, s.game.speed_presets.as_slice(), s.controls.speed),
            (1500, &[500, 3000, 10_000_000][..], Some(Binding::key(BoundKey::Q)))
        );
        assert!(s.game.autobuy && s.game.autobuy_windup_ms == 0);
        assert_eq!(parsed("[controls]\nspeed_key = \"off\"\n").controls.speed, None);
        for bad in [
            "[game]\nspeed = 0",
            "[game]\nspeed = -1",
            "[game]\nspeed = \"x\"",
            "[game]\nspeed = inf",
            "[game]\nspeed = 0.0001",
            "[game]\nspeed_presets = [1, 2, \"x\"]",
            "[game]\nspeed_presets = []",
            "[game]\nspeed_presets = 2",
            "[controls]\nspeed_key = \"F13\"",
            "[controls]\nspeed_key = \"F0\"",
            "[controls]\nspeed_key = \"F+1\"",
            "[controls]\nspeed_key = \"ab\"",
            "[controls]\nspeed_key = 5",
            "[game]\nautobuy_windup_ms = -1",
        ] {
            assert!(parse(&format!("{bad}\n"), base()).is_err(), "{bad}");
        }
        assert_eq!(parsed("[controls]\nspeed_key = \"f11\"\n").controls.speed, Some(Binding::key(BoundKey::F11)));
    }

    /// The report key defaults to F12, can be switched off, and may not share the speed key.
    #[test]
    fn report_key_and_journal_keys_default_parse_and_reject() {
        let d = parsed("");
        assert_eq!(
            (d.controls.report, d.debug.journal, d.debug.journal_keep),
            (Some(Binding::key(BoundKey::F12)), true, 10)
        );
        let s = parsed("[controls]\nreport_key = \"f10\"\n[debug]\njournal = false\njournal_keep = 3\n");
        assert_eq!(
            (s.controls.report, s.debug.journal, s.debug.journal_keep),
            (Some(Binding::key(BoundKey::F10)), false, 3)
        );
        assert_eq!(parsed("[controls]\nreport_key = \"off\"\n").controls.report, None);
        for bad in ["[debug]\njournal_keep = 0", "[debug]\njournal_keep = 1001", "[debug]\njournal = \"on\""] {
            assert!(parse(&format!("{bad}\n"), base()).is_err(), "{bad}");
        }
        assert_eq!(
            refused("[controls]\nspeed_key = \"F12\"\n"),
            "controls.report_key and controls.speed_key must differ"
        );
        let moved = parsed("[controls]\nspeed_key = \"F12\"\nreport_key = \"F9\"\n");
        assert_eq!(
            (moved.controls.speed, moved.controls.report),
            (Some(Binding::key(BoundKey::F12)), Some(Binding::key(BoundKey::F9)))
        );
    }

    /// Every input has a binding that defaults to what the window always did.
    #[test]
    fn control_bindings_default_to_what_the_window_did() {
        let d = parsed("").controls;
        for (binding, canonical) in [
            (d.exit, "Escape"),
            (d.menu, "mouse:right"),
            (d.camera, "mouse:left"),
            (d.shop, "mouse:left"),
            (d.zoom, "wheel"),
            (d.shift, "Shift"),
            (d.speed, "F9"),
            (d.report, "F12"),
        ] {
            assert_eq!(binding.map(|binding| binding.to_string()).as_deref(), Some(canonical));
        }
        assert!(!d.zoom_inverted);
    }

    #[test]
    fn camera_sensitivity_accepts_its_modes_and_defaults_to_relative() {
        assert_eq!(parsed("").controls.camera_sensitivity, CameraSensitivity::Relative);
        for (value, expected) in [("relative", CameraSensitivity::Relative), ("original", CameraSensitivity::Original)]
        {
            assert_eq!(
                parsed(&format!("[controls]\ncamera_sensitivity = \"{value}\"\n")).controls.camera_sensitivity,
                expected,
                "{value}"
            );
        }
        assert!(parse("[controls]\ncamera_sensitivity = \"invalid\"\n", base()).is_err());
        assert!(parse("[controls]\ncamera_sensitivity = true\n", base()).is_err());
    }

    /// A control takes a key, a mouse button or the wheel with modifiers, or is off.
    #[test]
    fn a_control_binding_names_a_trigger_with_modifiers_or_is_off() {
        let s = parsed(
            "[controls]\nexit_key = \"off\"\ncamera_key = \"shift+Mouse:Right\"\nmenu_key = \"mouse:middle\"\nzoom_key = \"ctrl+wheel\"\nzoom_invert = true\n",
        );
        assert_eq!(s.controls.exit, None);
        assert_eq!(s.controls.camera.map(|binding| binding.to_string()).as_deref(), Some("shift+mouse:right"));
        assert_eq!(s.controls.zoom.map(|binding| binding.to_string()).as_deref(), Some("ctrl+wheel"));
        assert!(s.controls.zoom_inverted);
        for (name, text) in [
            ("the camera and the shop share a button", "camera_key = \"mouse:middle\"\nshop_key = \"mouse:middle\""),
            ("a modified binding is not the plain one", "menu_key = \"shift+mouse:left\""),
            ("the exit may be a modified letter", "exit_key = \"ctrl+Q\""),
            ("the menu's back key may be the exit key", "back_key = \"F12\"\nexit_key = \"F12\"\nreport_key = \"F11\""),
            ("a panel key's default may be the menu key's", "menu_key = \"P\"\nexit_key = \"F10\""),
            ("the back key's default may be the menu key's", "menu_key = \"Escape\"\nexit_key = \"F10\""),
            ("the menu keys may be moved", "back_key = \"Backspace\"\npeek_key = \"shift+O\"\nsearch_key = \"F6\""),
        ] {
            assert!(parse(&format!("[controls]\n{text}\n"), base()).is_ok(), "{name}");
        }
    }

    /// Bindings that cannot work together are refused, naming the keys.
    #[test]
    fn control_bindings_that_cannot_work_together_are_refused() {
        for (text, message_starts) in [
            ("exit_key = \"F12\"", "controls.exit_key and controls.report_key must differ"),
            ("menu_key = \"mouse:left\"", "controls.camera_key and controls.menu_key must differ"),
            ("zoom_key = \"mouse:left\"", "controls.zoom_key must be the wheel"),
            ("speed_key = \"wheel\"", "controls.speed_key cannot be the wheel"),
            ("exit_key = \"Enter\"", "controls.exit_key cannot be"),
            ("exit_key = \"shift+ArrowUp\"", "controls.exit_key cannot be"),
            ("shop_key = \"meta+x\"", "`controls.shop_key` must be a key ("),
            ("search_key = \"1\"", "controls.search_key cannot be"),
            ("peek_key = \"Backspace\"", "controls.peek_key cannot be"),
            ("peek_key = \"mouse:middle\"", "controls.peek_key must be a keyboard key"),
            ("back_key = \"wheel\"", "controls.back_key cannot be the wheel"),
            ("search_key = \"Tab\"", "controls.search_key cannot be Tab"),
            ("peek_key = \"F5\"\nsearch_key = \"F5\"", "controls.peek_key and controls.search_key must differ"),
            ("back_key = \"mouse:right\"", "controls.back_key must be a keyboard key"),
        ] {
            let message = refused(&format!("[controls]\n{text}\n"));
            assert!(message.starts_with(message_starts), "{text}: {message}");
        }
    }

    /// The modern secondary motion is on by default and off in `original()`; invalid values are refused and the
    /// removed flat keys are unknown.
    #[test]
    fn secondary_physics_key_defaults_on_and_the_original_stays_off() {
        assert!(VisualOptions::default().secondary_physics);
        assert!(!VisualOptions::original().secondary_physics);
        assert!(parsed("").visual.secondary_physics);
        assert!(parsed("[modern]\nsecondary_physics = true\n").visual.secondary_physics);
        assert!(!parsed("[modern]\nsecondary_physics = false\n").visual.secondary_physics);
        assert!(parse("[modern]\nsecondary_physics = \"maybe\"\n", base()).is_err());
        assert!(refused("[modern]\nhair_physics = true\n").starts_with("unknown key `modern.hair_physics`"));
        assert!(parse("[modern]\nsecondary_contacts = true\n", base()).is_err());
        assert!(parse("collisions = \"modern\"\n", base()).is_err());
    }

    /// First run: the missing explicit file is created from the registry and loads as the defaults.
    #[test]
    fn load_or_create_writes_the_documented_defaults_when_the_file_is_missing() {
        let scratch = openosaka_testkit::Scratch::new("first-run");
        let path = scratch.join("nested/openosaka-app.toml");
        let settings = Settings::load_or_create(Some(&path), None).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), default_settings_text());
        assert_eq!(settings.source.as_deref(), Some(path.as_path()));
        let defaults = Settings { source: settings.source.clone(), ..Settings::default() };
        assert_eq!(settings, defaults);
    }

    #[test]
    fn failed_first_run_creation_keeps_the_frontend_for_overrides() {
        let scratch = openosaka_testkit::Scratch::new("first-run-surface");
        let path = scratch.join("tsu_han.cfg");
        let settings = Settings::load_or_create(Some(&path), Some(Mode::Wallpaper)).unwrap();
        let overrides =
            Overrides { set: vec![("wallpaper.controls.camera_key".into(), "off".into())], ..Overrides::default() };
        assert!(settings.with_overrides(&overrides).unwrap().controls.camera.is_none());
    }

    /// An existing file is never rewritten.
    #[test]
    fn load_or_create_keeps_an_existing_file() {
        let scratch = openosaka_testkit::Scratch::new("first-run-keep");
        let path = scratch.join("settings.toml");
        std::fs::write(&path, "[audio]\nvolume = 7\n").unwrap();
        assert_eq!(Settings::load_or_create(Some(&path), None).unwrap().audio.volume, 7);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[audio]\nvolume = 7\n");
    }

    #[cfg(unix)]
    #[test]
    fn load_or_create_uses_defaults_when_creation_is_forbidden() {
        use std::os::unix::fs::PermissionsExt;

        struct RestorePermissions(std::path::PathBuf);
        impl Drop for RestorePermissions {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            }
        }

        let scratch = openosaka_testkit::Scratch::new("first-run-locked");
        let locked = scratch.join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        let _restore = RestorePermissions(locked.clone());
        let probe = locked.join("probe");
        if std::fs::File::create(&probe).is_ok() {
            std::fs::remove_file(probe).unwrap();
            return;
        }
        let path = locked.join("settings.toml");
        let loaded = Settings::load_or_create(Some(&path), None).unwrap();
        assert_eq!(loaded.audio.volume, Settings::default().audio.volume);
        assert!(!path.exists());
    }

    #[test]
    fn mipmaps_defaults_off_and_parses() {
        assert!(!Settings::default().graphics.mipmaps);
        assert!(!parsed("").graphics.mipmaps);
        assert!(parsed("[graphics]\nmipmaps = true\n").graphics.mipmaps);
        assert!(!parsed("[graphics]\nmipmaps = false\n").graphics.mipmaps);
    }

    #[test]
    fn mipmaps_rejects_garbage() {
        for bad in ["\"maybe\"", "\"\"", "1", "\"on\"", "\"true\""] {
            assert!(parse(&format!("[graphics]\nmipmaps = {bad}\n"), base()).is_err(), "{bad:?}");
        }
        assert!(parse("[graphics]\nmipmaps = true\nmipmaps = false\n", base()).is_err());
    }

    /// Every enum key of `[graphics]`: the default, every accepted value and the refused ones.
    #[test]
    fn graphics_enum_keys_default_accept_their_values_and_refuse_the_rest() {
        let value = |settings: &Settings, key: &str| keys::key(key).unwrap().get(settings).unwrap();
        for (name, rejected) in [
            ("graphics.texture_compression", ["\"bc7\"", "true"]),
            ("graphics.antialiasing", ["\"msaa16\"", "4"]),
            ("graphics.post_aa", ["\"taa\"", "true"]),
        ] {
            let key = keys::key(name).unwrap();
            let (section, short) = name.split_once('.').unwrap();
            let default = key.default_value().unwrap();
            assert_eq!(value(&parsed(""), name), default, "{name} default");
            let toml::Value::String(first) = &default else { panic!("{name} is a text key") };
            let accepted = key.values.split(" | ").map(|text| text.trim_matches('"').to_owned());
            for choice in accepted.chain([first.clone()]) {
                let settings = parsed(&format!("[{section}]\n{short} = \"{choice}\"\n"));
                assert_eq!(value(&settings, name), toml::Value::String(choice.clone()), "{name} = {choice}");
            }
            for bad in rejected {
                let error = parse(&format!("[{section}]\n{short} = {bad}\n"), base()).unwrap_err().to_string();
                assert!(error.starts_with(&format!("`{name}` must be")), "{name} = {bad}: {error}");
            }
        }
        assert_eq!(
            refused("[graphics]\npost_aa = \"taa\"\n"),
            "`graphics.post_aa` must be \"off\", \"fxaa\" or \"smaa\" (found \"taa\")"
        );
    }

    /// The proportional UI viewport is 480 high at the canvas aspect, so every `WindowConfig` canvas of the same
    /// height scales the UI by the same physical factor; a clipped window's is the middle clipped canvas, which has a TV
    /// place of its own; `original` and the source fixtures keep the canvas.
    #[test]
    fn proportional_ui_viewport_normalizes_height_and_original_keeps_the_canvas() {
        let proportional = VisualOptions::default();
        assert_eq!(proportional.ui_scale, UiScale::Proportional);
        assert_eq!(
            [(640, 480), (800, 600), (1280, 1024)].map(|canvas| proportional.ui_viewport(canvas)),
            [(640, 480), (640, 480), (600, 480)],
        );
        for side in [640, 800, 1200] {
            assert_eq!(proportional.ui_viewport((side, side)), (800, 800), "clipped {side}");
        }
        assert_eq!(proportional.ui_viewport((640, 0)), (640, 0));
        assert_eq!(proportional.ui_viewport((u32::MAX, 1)), (u32::MAX, 480));
        let original = VisualOptions::original();
        assert_eq!(original.ui_viewport((1280, 1024)), (1280, 1024));
        assert_eq!(original.ui_viewport((800, 800)), (800, 800));
        assert_eq!(parsed("[display]\nui_scale = \"original\"\n").visual.ui_scale, UiScale::Original);
        assert!(parse("[display]\nui_scale = \"huge\"\n", base()).is_err());
    }

    #[test]
    fn comments_blank_lines_and_values() {
        let s = parsed(
            "# note\n\n[graphics]\n  backend = \"vulkan\" \n[window]\nwidth = 1920\nheight = 1080\nfullscreen = \"borderless\"\n[frame]\npresent_mode = \"immediate\"\nlatency = 2\nmax_fps = 144\n[game]\npacing = \"original\"\n[audio]\nenabled = false\nvolume = 40\n",
        );
        assert_eq!(s.graphics.backend, Backend::Vulkan);
        assert_eq!(s.game.pacing, Pacing::Original);
        assert_eq!(s.window.size, Some((1920, 1080)));
        assert_eq!(s.window.fullscreen, Fullscreen::Borderless);
        assert!(s.frame.present_mode == PresentMode::Immediate && s.audio.enabled == Some(false));
        assert_eq!((s.frame.max_fps, s.audio.volume), (Some(144), 40));
    }

    #[test]
    fn wallpaper_keys_default_and_parse() {
        let d = parsed("");
        assert_eq!((d.mode, d.wallpaper.output.as_deref()), (Mode::Window, None));
        let s = parsed("[app]\nmode = \"wallpaper\"\n[wallpaper]\noutput = \"DP-1\"\n");
        assert_eq!((s.mode, s.wallpaper.output.as_deref()), (Mode::Wallpaper, Some("DP-1")));
        let s = parsed("[app]\nmode = \"window\"\n[wallpaper]\noutput = \"all\"\n");
        assert_eq!((s.mode, s.wallpaper.output), (Mode::Window, None));
        let s = parsed("[wallpaper]\noutput = \"DP-1, HDMI-A-1\"\n");
        assert_eq!(output_names(s.wallpaper.output.as_deref().unwrap_or("")), ["DP-1", "HDMI-A-1"]);
        let names = ["DP-1", "Dell, 27\"", "\\\\.\\DISPLAY1"];
        assert_eq!(
            output_names(&output_spec(&names)),
            names,
            "a comma or a backslash in a name survives the round trip"
        );
        assert_eq!(output_names("Dell\\, 27\" , DP-1"), ["Dell, 27\"", "DP-1"]);
        assert_eq!(output_names(" , ,"), Vec::<String>::new(), "empty items name nothing");
        assert!(d.describe().contains("app.mode=window wallpaper.output=all wallpaper.idle_pause_s=300"));
        assert_eq!(d.wallpaper.idle_pause_s, 300);
        assert_eq!(parsed("[wallpaper]\nidle_pause_s = 0\n").wallpaper.idle_pause_s, 0);
        assert_eq!(parsed("[wallpaper]\nidle_pause_s = 600\n").wallpaper.idle_pause_s, 600);
    }

    #[test]
    fn wallpaper_conditions_have_their_defaults_and_take_one_of_four_actions() {
        use ConditionAction::{Keep, Mute, Pause, Stop};
        let wallpaper = |text: &str| parsed(text).wallpaper;
        let actions = |w: &WallpaperSettings| {
            [w.on_focused, w.on_maximized, w.on_fullscreen, w.on_audio, w.on_battery, w.on_power_saver]
        };
        assert_eq!(actions(&wallpaper("")), [Keep, Pause, Pause, Mute, Stop, Stop]);
        assert!(wallpaper("").per_monitor && !wallpaper("[wallpaper]\nper_monitor = false\n").per_monitor);
        for (text, action) in [("keep", Keep), ("mute", Mute), ("pause", Pause), ("stop", Stop)] {
            let set = wallpaper(&format!("[wallpaper]\non_maximized = \"{text}\"\n"));
            assert_eq!(set.on_maximized, action, "{text}");
            assert_eq!(set.on_fullscreen, Pause, "{text}: only the named condition changes");
        }
        assert_eq!(
            refused("[wallpaper]\non_battery = \"off\"\n"),
            "`wallpaper.on_battery` must be \"keep\", \"mute\", \"pause\" or \"stop\" (found \"off\")"
        );
        assert!(Keep < Mute && Mute < Pause && Pause < Stop, "the strongest action wins");
    }

    #[test]
    fn wallpaper_keys_reject_invalid_and_duplicate() {
        assert!(refused("[app]\nmode = \"desktop\"\n").starts_with("`app.mode` must be"));
        assert!(refused("[wallpaper]\noutput = \"\"\n").starts_with("`wallpaper.output` must be"));
        assert!(refused("[wallpaper]\nidle_pause_s = -1\n").contains("`wallpaper.idle_pause_s` must be an integer"));
        assert!(parse("[wallpaper]\nidle_pause_s = \"x\"\n", base()).is_err());
        for duplicate in [
            "[wallpaper]\nidle_pause_s = 1\nidle_pause_s = 2\n",
            "[app]\nmode = \"window\"\nmode = \"wallpaper\"\n",
            "[wallpaper]\noutput = \"a\"\noutput = \"b\"\n",
        ] {
            assert!(parse(duplicate, base()).is_err(), "{duplicate}");
        }
    }

    /// Errors name the key, the section or the expectation.
    #[test]
    fn errors_name_the_key() {
        assert_eq!(
            refused("[frame]\npresent_mode = \"on\"\n"),
            "`frame.present_mode` must be \"fifo\", \"fifo-relaxed\", \"mailbox\" or \"immediate\" (found \"on\")"
        );
        assert_eq!(
            refused("[graphics]\nbackend = \"metal\"\n"),
            "`graphics.backend` must be \"auto\", \"vulkan\", \"dx12\" or \"opengl\" (found \"metal\")"
        );
        assert_eq!(refused("[audio]\nvolume = 101\n"), "`audio.volume` must be an integer 0..=100 (found 101)");
        assert_eq!(
            refused("[x]\na = 1\n"),
            "unknown section [x]; sections: paths, app, game, window, display, interface, graphics, color, frame, audio, modern, wallpaper, controls, drag, debug"
        );
        assert_eq!(
            refused("[display]\nx = 1\n"),
            format!("unknown key `display.x`; keys of [display]: {}", keys::section_keys("display").join(", "))
        );
        assert!(refused("[display]\nx = 1\n").contains("keys of [display]: resolution, fit"));
        assert_eq!(refused("x = 1\n"), "top-level key `x`: settings live in sections, e.g. [display]");
        assert_eq!(refused("fps = 60\n"), "top-level key `fps`: settings live in sections, e.g. [display]");
        assert!(refused("[window]\nwidth = 0\nheight = 1\n").starts_with("`window.width` must be an integer 1..="));
        assert!(!refused("[game\n").is_empty(), "a malformed file is reported");
    }

    #[test]
    fn a_wrong_type_is_refused_with_the_key_even_for_nested_tables() {
        assert!(refused("[frame.present_mode]\nx = 1\n").starts_with("`frame.present_mode` must be"));
    }

    #[test]
    fn visual_controls_reject_invalid_values_and_duplicates_instead_of_falling_back() {
        for (key, valid, invalid) in
            [("smooth_transitions", "false", "\"original\""), ("smooth_lighting", "false", "\"false\"")]
        {
            assert!(parse(&format!("[modern]\n{key} = {invalid}\n"), base()).is_err(), "{key} accepted {invalid}");
            assert!(
                parse(&format!("[modern]\n{key} = {valid}\n{key} = {valid}\n"), base()).is_err(),
                "{key} accepted a duplicate"
            );
        }
    }

    #[test]
    fn size_needs_both_extents() {
        assert_eq!(refused("[window]\nwidth = 800\n"), "window.width and window.height must be set together");
        assert_eq!(refused("[window]\nheight = 600\n"), "window.width and window.height must be set together");
        assert_eq!(parsed("[window]\nwidth = 800\nheight = 600\n").window.size, Some((800, 600)));
        let width_only = Overrides { set: vec![("window.width".into(), "640".into())], ..Overrides::default() };
        assert!(
            Settings::default().with_overrides(&width_only).unwrap_err().to_string().contains("must be set together")
        );
        let file = parsed("[window]\nwidth = 800\nheight = 600\n");
        assert_eq!(file.with_overrides(&width_only).unwrap().window.size, Some((640, 600)));
    }

    #[test]
    fn fit_defaults_to_expand_both_and_accepts_the_four_named_modes() {
        assert_eq!(parsed("").fit, Fit::ExpandBoth);
        for (name, fit) in [
            ("letterbox", Fit::Letterbox),
            ("expand-horizontal", Fit::ExpandHorizontal),
            ("expand-vertical", Fit::ExpandVertical),
            ("expand-both", Fit::ExpandBoth),
        ] {
            let settings = parsed(&format!("[display]\nfit = \"{name}\"\n"));
            assert_eq!(settings.fit, fit, "{name}");
            assert!(settings.describe().contains(&format!("display.fit={name} ")));
        }
    }

    #[test]
    fn fit_rejects_invalid_and_duplicate() {
        for name in ["bars", "expand", "cover", ""] {
            assert!(refused(&format!("[display]\nfit = \"{name}\"\n")).starts_with("`display.fit` must be"), "{name}");
        }
        assert!(parse("[display]\nfit = \"letterbox\"\nfit = \"expand-both\"\n", base()).is_err());
    }

    #[test]
    fn max_fps_zero_is_uncapped_and_volume_is_bounded() {
        assert_eq!(parsed("[frame]\nmax_fps = 0\n").frame.max_fps, None);
        assert!(parse("[frame]\nmax_fps = -1\n", base()).is_err());
        assert_eq!(parsed("[audio]\nvolume = 0\n").audio.volume, 0);
        assert_eq!(parsed("[audio]\nvolume = 100\n").audio.volume, 100);
        assert!(parse("[audio]\nvolume = 101\n", base()).is_err());
        assert!(parse("[audio]\nvolume = -1\n", base()).is_err());
    }

    #[test]
    fn battery_fps_defaults_to_30_and_zero_is_no_cap() {
        assert_eq!(Settings::default().frame.battery_fps, 30);
        assert_eq!(parsed("[frame]\nlatency = 1\n").frame.battery_fps, 30);
        assert_eq!(parsed("[frame]\nbattery_fps = 15\n").frame.battery_fps, 15);
        assert_eq!(parsed("[frame]\nbattery_fps = 0\n").frame.battery_fps, 0);
        assert!(refused("[frame]\nbattery_fps = -1\n").starts_with("`frame.battery_fps` must be an integer"));
        assert!(parse("[frame]\nbattery_fps = \"x\"\n", base()).is_err());
        assert!(parse("[frame]\nbattery_fps = 30\nbattery_fps = 15\n", base()).is_err());
        assert!(Settings::default().describe().contains("frame.max_fps=60 frame.battery_fps=30 audio.enabled"));
    }

    #[test]
    fn render_scale_defaults_to_one_and_refuses_what_is_out_of_range() {
        assert_eq!(Settings::default().graphics.render_scale_milli, 1000);
        assert_eq!(parsed("[frame]\nlatency = 1\n").graphics.render_scale_milli, 1000);
        assert_eq!(parsed("[graphics]\nrender_scale = 0.5\n").graphics.render_scale_milli, 500);
        assert_eq!(parsed("[graphics]\nrender_scale = 0.75\n").graphics.render_scale_milli, 750);
        assert_eq!(
            parsed("[graphics]\nrender_scale = 1.5\n").graphics.render_scale_milli,
            1500,
            "above 1 supersamples"
        );
        assert_eq!(parsed("[graphics]\nrender_scale = 2.0\n").graphics.render_scale_milli, 2000, "the highest");
        assert_eq!(
            parsed("[graphics]\nrender_scale = 1\n").graphics.render_scale_milli,
            1000,
            "an integer is a number"
        );
        assert_eq!(parsed("[graphics]\nrender_scale = 0.25\n").graphics.render_scale_milli, 250);
        assert_eq!(parsed("[graphics]\nrender_scale = 0.3333\n").graphics.render_scale_milli, 333, "thousandths");
        assert_eq!(
            refused("[graphics]\nrender_scale = 0.249\n"),
            "`graphics.render_scale` must be a number 0.25..=2 (found 0.249)"
        );
        assert_eq!(
            refused("[graphics]\nrender_scale = 2.001\n"),
            "`graphics.render_scale` must be a number 0.25..=2 (found 2.001)"
        );
        assert!(refused("[graphics]\nrender_scale = 20\n").starts_with("`graphics.render_scale` must be a number"));
        assert!(refused("[graphics]\nrender_scale = 0\n").starts_with("`graphics.render_scale` must be a number"));
        assert!(refused("[graphics]\nrender_scale = -0.5\n").starts_with("`graphics.render_scale` must be a number"));
        assert!(
            refused("[graphics]\nrender_scale = \"half\"\n").starts_with("`graphics.render_scale` must be a number")
        );
        assert!(parse("[graphics]\nrender_scale = 0.5\nrender_scale = 0.75\n", base()).is_err());

        let key = crate::keys::key("graphics.render_scale").unwrap();
        assert_eq!(key.parse_cli("0.5").unwrap().as_float(), Some(0.5));
        assert!(key.parse_cli("big").is_err() && key.parse_cli("2.001").is_err());
        assert_eq!(key.default_value().unwrap().as_float(), Some(1.0));
    }

    #[test]
    fn a_hidden_game_is_silent_unless_the_file_says_otherwise() {
        assert!(Settings::default().audio.mute_when_hidden);
        assert!(parsed("[audio]\nvolume = 7\n").audio.mute_when_hidden);
        assert!(!parsed("[audio]\nmute_when_hidden = false\n").audio.mute_when_hidden);
        assert!(
            refused("[audio]\nmute_when_hidden = 1\n").starts_with("`audio.mute_when_hidden` must be true or false")
        );
        assert!(Settings::default().describe().contains("audio.volume=50 audio.mute_when_hidden=on app.mode"));
    }

    #[test]
    fn relative_paths_use_file_dir_and_keep_spaces() {
        let s = parsed("[paths]\ncontent = \"my content/pack#1\"\nsaves = \"/abs path/state\"\n");
        assert_eq!(s.content, Some(PathBuf::from("/cfg dir/my content/pack#1")));
        assert_eq!(parsed("").content, None);
        assert!(parse("[paths]\ncontent = \"\"\n", base()).is_err());
        assert_eq!(s.saves, Some(PathBuf::from("/abs path/state")));
    }

    #[test]
    fn the_old_flat_assets_key_is_just_an_unknown_top_level_key() {
        assert_eq!(
            refused("assets = \"./native-assets\"\n"),
            "top-level key `assets`: settings live in sections, e.g. [display]"
        );
    }

    #[test]
    fn mods_default_next_to_content_and_the_key_overrides_it() {
        let settings = Settings { source: Some(PathBuf::from("/cfg dir/settings.toml")), ..Settings::default() };
        assert_eq!(settings.mods_dir(), PathBuf::from("/cfg dir/mods"));
        let moved = Settings { content: Some(PathBuf::from("/data/open content")), ..Settings::default() };
        assert_eq!(moved.mods_dir(), PathBuf::from("/data/mods"));
        let s = parsed("[paths]\nmods = \"my mods\"\n");
        assert_eq!(s.mods, Some(PathBuf::from("/cfg dir/my mods")));
        assert_eq!(s.mods_dir(), PathBuf::from("/cfg dir/my mods"));
        assert_eq!(parsed("").mods, None);
        assert!(parse("[paths]\nmods = \"\"\n", base()).is_err());
    }

    #[test]
    fn content_defaults_next_to_the_settings_file_and_missing_content_explains_the_import() {
        let settings = Settings { source: Some(PathBuf::from("/cfg dir/settings.toml")), ..Settings::default() };
        assert_eq!(settings.content_path(), PathBuf::from("/cfg dir/content"));
        let content = settings.content_path();
        assert_eq!(
            settings.content_dir().unwrap_err().to_string(),
            format!(
                "content not found at {}; run: openosaka import --game <original-dir> --content {}",
                content.display(),
                content.display()
            )
        );
    }

    /// Defaults < file < `--set` < `--content`.
    #[test]
    fn cli_overrides_file() {
        let file =
            parsed("[paths]\ncontent = \"a\"\n[graphics]\nbackend = \"vulkan\"\n[game]\npacing = \"original\"\n");
        let overrides = Overrides {
            content: Some("cli".into()),
            set: vec![
                ("graphics.backend".into(), "opengl".into()),
                ("paths.content".into(), "from-set".into()),
                ("audio.volume".into(), "40".into()),
            ],
            ..Overrides::default()
        };
        let s = file.clone().with_overrides(&overrides).unwrap();
        assert_eq!(s.content, Some(PathBuf::from("cli")));
        assert_eq!((s.graphics.backend, s.game.pacing, s.audio.volume), (Backend::OpenGl, Pacing::Original, 40));
        let set_only = Overrides { set: vec![("paths.content".into(), "from-set".into())], ..Overrides::default() };
        assert_eq!(file.with_overrides(&set_only).unwrap().content, Some(PathBuf::from("from-set")));
        assert_eq!(Settings::default().with_overrides(&Overrides::default()).unwrap(), Settings::default());
    }

    #[test]
    fn bad_overrides_are_refused_with_the_registry_message() {
        let one = |name: &str, text: &str| {
            Settings::default()
                .with_overrides(&Overrides { set: vec![(name.into(), text.into())], ..Overrides::default() })
                .unwrap_err()
                .to_string()
        };
        assert_eq!(
            one("frame.present_mode", "vsync"),
            "`frame.present_mode` must be \"fifo\", \"fifo-relaxed\", \"mailbox\" or \"immediate\" (found \"vsync\")"
        );
        assert_eq!(one("frame.latency", "9"), "`frame.latency` must be an integer 1..=3 (found 9)");
        assert!(one("display.nope", "1").starts_with("unknown key `display.nope`; keys of [display]: "));
        assert!(one("fps", "60").starts_with("unknown key `fps`; keys look like `section.key`"));
        assert_eq!(one("controls.speed_key", "F12"), "controls.report_key and controls.speed_key must differ");
    }

    #[test]
    fn defined_keys_lists_the_uncommented_dotted_keys() {
        let text = "# audio.volume stays a comment\n[audio]\n# volume = 5\nenabled = false\n[frame]\nlatency = 2\n";
        let keys: Vec<String> = defined_keys(text).unwrap().into_iter().collect();
        assert_eq!(keys, ["audio.enabled", "frame.latency"]);
        assert!(defined_keys("[audio\n").is_err());
        assert!(defined_keys(&default_settings_text()).unwrap().is_empty());
    }

    #[test]
    fn default_path_selection() {
        let tail = Path::new("openosaka").join("settings.toml");
        // An absolute path of the host: `/x` has no drive, so it is relative on Windows.
        let root = if cfg!(windows) { "C:/" } else { "/" };
        let (x, h) = (format!("{root}x"), format!("{root}h"));
        assert_eq!(default_path(env(&[("XDG_CONFIG_HOME", &x), ("HOME", &h)]), false), Some(Path::new(&x).join(&tail)));
        assert_eq!(
            default_path(env(&[("XDG_CONFIG_HOME", ""), ("HOME", &h)]), false),
            Some(Path::new(&h).join(".config").join(&tail))
        );
        assert_eq!(
            default_path(env(&[("XDG_CONFIG_HOME", "relative"), ("HOME", &h)]), false),
            Some(Path::new(&h).join(".config").join(&tail))
        );
        assert_eq!(default_path(env(&[]), false), None);
        assert_eq!(
            default_path(env(&[("APPDATA", "C:\\Users\\a"), ("HOME", "/h")]), true),
            Some(PathBuf::from("C:\\Users\\a").join("OpenOsaka").join("settings.toml"))
        );
        assert_eq!(default_path(env(&[("HOME", "/h")]), true), None);
    }

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |key: &str| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| OsString::from(v))
    }

    #[test]
    fn window_mode_pairs_use_the_dotted_keys() {
        assert_eq!(WindowMode::Clipped.pairs(), [("window.fullscreen", "windowed"), ("window.clip", "on")]);
        assert_eq!(WindowMode::Borderless.pairs(), [("window.fullscreen", "borderless"), ("window.clip", "off")]);
        assert!(WindowMode::try_from(3).is_err());
        for mode in [WindowMode::Clipped, WindowMode::Plain, WindowMode::Borderless] {
            for (name, text) in mode.pairs() {
                assert!(keys::key(name).is_some_and(|key| key.parse_cli(text).is_ok()), "{name}={text}");
            }
        }
    }

    #[test]
    fn persistence_keys_default_and_parse() {
        let d = parsed("");
        assert_eq!((d.game.persistence, d.saves, d.game.save.as_str()), (None, None, "default"));
        let s = parsed("[game]\npersistence = false\nsave = \"second-run\"\n[paths]\nsaves = \"profile dir\"\n");
        assert_eq!((s.game.persistence, s.saves), (Some(false), Some(PathBuf::from("/cfg dir/profile dir"))));
        assert_eq!(s.game.save.as_str(), "second-run");
        assert!(refused("[game]\npersistence = \"yes\"\n").starts_with("`game.persistence` must be true or false"));
        assert!(refused("[paths]\nsaves = \"\"\n").starts_with("`paths.saves` must be a non-empty string"));
        for bad in ["", "Mine", "a/b", "../x", "con", "-x"] {
            assert!(parse(&format!("[game]\nsave = \"{bad}\"\n"), base()).is_err(), "{bad:?} is not a save name");
        }
        assert!(refused("[game]\nsave = \"A\"\n").contains("not a save name"));
        assert!(parse("[game]\npersistence = true\npersistence = false\n", base()).is_err());
    }

    /// An absolute directory on the host: the XDG rules ignore a relative `XDG_STATE_HOME`, and `/x` has no drive on Windows.
    const ABSOLUTE: &str = if cfg!(windows) { "C:\\x" } else { "/x" };

    #[test]
    fn state_dir_follows_the_xdg_and_windows_rules() {
        let tail = Path::new("openosaka");
        assert_eq!(
            default_state_dir(env(&[("XDG_STATE_HOME", ABSOLUTE), ("HOME", "/h")]), false),
            Some(Path::new(ABSOLUTE).join(tail))
        );
        for xdg in ["", "relative/state"] {
            assert_eq!(
                default_state_dir(env(&[("XDG_STATE_HOME", xdg), ("HOME", "/h")]), false),
                Some(Path::new("/h/.local/state").join(tail))
            );
        }
        assert_eq!(default_state_dir(env(&[]), false), None);
        assert_eq!(
            default_state_dir(env(&[("LOCALAPPDATA", "C:\\L"), ("HOME", "/h")]), true),
            Some(PathBuf::from("C:\\L").join("OpenOsaka"))
        );
        assert_eq!(default_state_dir(env(&[("HOME", "/h")]), true), None);
    }

    const STATE: &[(&str, &str)] = &[("XDG_STATE_HOME", ABSOLUTE)];

    fn resolve(
        file: &str,
        cli: PersistenceArgs,
        stateless: bool,
        vars: &[(&str, &str)],
    ) -> Result<Option<Persistence>, SettingsError> {
        parsed(file).persistence(&cli, stateless, env(vars), false)
    }

    #[test]
    fn ordinary_runs_default_on_with_the_state_root_and_explicit_off_wins() {
        let state = Path::new(ABSOLUTE).join("openosaka");
        let on = resolve("", PersistenceArgs::default(), false, STATE).unwrap().unwrap();
        assert_eq!(on.dir(), state.join("saves").join("default"));
        assert!(!on.recover);
        let file_dir = resolve("[paths]\nsaves = \"p\"\n", PersistenceArgs::default(), false, STATE).unwrap().unwrap();
        assert_eq!(file_dir.saves, PathBuf::from("/cfg dir/p"));
        let cli_dir = PersistenceArgs { saves_dir: Some("c".into()), ..Default::default() };
        assert_eq!(
            resolve("[paths]\nsaves = \"p\"\n", cli_dir, false, STATE).unwrap().unwrap().saves,
            PathBuf::from("c")
        );
        assert!(resolve("[game]\npersistence = false\n", PersistenceArgs::default(), false, STATE).unwrap().is_none());
        let cli_on = PersistenceArgs { persistence: Some(true), ..Default::default() };
        assert!(resolve("[game]\npersistence = false\n", cli_on, false, STATE).unwrap().is_some());
        let cli_off = PersistenceArgs { persistence: Some(false), ..Default::default() };
        assert!(resolve("", cli_off, false, STATE).unwrap().is_none());
        let error = resolve("", PersistenceArgs::default(), false, &[]).unwrap_err().to_string();
        assert!(error.contains("--saves-dir"), "{error}");
    }

    #[test]
    fn the_save_of_the_run_is_a_folder_of_the_saves_directory() {
        let named = resolve("[game]\nsave = \"second\"\n", PersistenceArgs::default(), false, STATE).unwrap().unwrap();
        assert_eq!(named.dir(), Path::new(ABSOLUTE).join("openosaka").join("saves").join("second"));
        let cli = PersistenceArgs { saves_dir: Some("c".into()), ..Default::default() };
        assert_eq!(
            resolve("[game]\nsave = \"second\"\n", cli, false, STATE).unwrap().unwrap().dir(),
            Path::new("c/second")
        );
    }

    #[test]
    fn headless_and_capture_never_reach_a_profile_without_explicit_cli_on_and_saves_dir() {
        assert!(resolve("", PersistenceArgs::default(), true, STATE).unwrap().is_none());
        // An implicitly loaded `game.persistence = true` (file) is an error, with or without a file saves directory.
        for file in ["[game]\npersistence = true\n", "[game]\npersistence = true\n[paths]\nsaves = \"p\"\n"] {
            let error = resolve(file, PersistenceArgs::default(), true, STATE).unwrap_err().to_string();
            assert!(error.contains("--persistence on"));
            let dir_only = PersistenceArgs { saves_dir: Some("d".into()), ..Default::default() };
            assert!(resolve(file, dir_only, true, STATE).is_err());
            let on_only = PersistenceArgs { persistence: Some(true), ..Default::default() };
            assert!(resolve(file, on_only, true, STATE).is_err());
        }
        let explicit = PersistenceArgs { persistence: Some(true), saves_dir: Some("d".into()), ..Default::default() };
        assert_eq!(resolve("", explicit, true, STATE).unwrap().unwrap().dir(), Path::new("d/default"));
        // An explicit off keeps the stateless behavior even over a file `true`.
        let off = PersistenceArgs { persistence: Some(false), ..Default::default() };
        assert!(resolve("[game]\npersistence = true\n", off, true, STATE).unwrap().is_none());
    }

    #[test]
    fn recover_needs_persistence_and_carries_through() {
        let recover = PersistenceArgs { recover_backup: true, ..Default::default() };
        let on = resolve("", recover.clone(), false, STATE).unwrap().unwrap();
        assert!(on.recover);
        assert!(
            resolve("[game]\npersistence = false\n", recover, false, STATE)
                .unwrap_err()
                .to_string()
                .contains("requires persistence")
        );
    }
}
