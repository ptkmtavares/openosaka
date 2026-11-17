use crate::defaults::{DEFAULT_JOURNAL_KEEP, DEFAULT_REPORT_KEY, DEFAULT_SPEED_KEY};

use super::*;

fn base() -> &'static Path {
    Path::new("/cfg dir")
}

#[test]
fn names_are_unique_grouped_by_section_and_documented() {
    let mut seen = std::collections::HashSet::new();
    let mut closed: Vec<&str> = Vec::new();
    let mut open = "";
    for key in keys() {
        assert!(seen.insert(key.name), "{} is listed twice", key.name);
        assert!(key.name.contains('.') && !key.doc.is_empty() && !key.values.is_empty(), "{}", key.name);
        assert!(!key.doc.contains(" = "), "{}: a doc line could look like a setting", key.name);
        if key.section() != open {
            assert!(!closed.contains(&key.section()), "{} is split across sections", key.name);
            closed.push(open);
            open = key.section();
        }
    }
    assert_eq!(sections(), ["paths", "game", "display", "window", "audio", "modern", "wallpaper", "controls", "debug"]);
}

/// Every default is a valid value of its key, every enum value round-trips through the field, and the human
/// `values` text names every enum choice.
#[test]
fn defaults_enum_values_and_getters_are_consistent() {
    for key in keys() {
        if !key.default.is_empty() {
            let parsed: toml::Table =
                format!("v = {}", key.default).parse().unwrap_or_else(|e| panic!("{}: {e}", key.name));
            key.check(&parsed["v"]).unwrap_or_else(|e| panic!("default of {}: {e}", key.name));
        }
        if let Kind::Enum(values) = key.kind {
            for value in values {
                assert!(key.values.contains(&format!("\"{value}\"")), "{} does not list {value}", key.name);
                let mut settings = Settings::default();
                let parsed = key.parse_cli(value).unwrap();
                key.apply(&mut settings, &parsed, base()).unwrap();
                assert_eq!(key.get(&settings), Some(Value::String((*value).to_owned())), "{}", key.name);
            }
        }
    }
}

/// The documented defaults, set explicitly, equal [`Settings::default`] except where a default stays `None`
/// (resolved at use): the same values the `Option` fields take when the file states them.
#[test]
fn every_documented_default_set_explicitly_matches_the_default_settings() {
    let mut text = String::new();
    let mut section = "";
    for key in keys().iter().filter(|key| !key.default.is_empty()) {
        if key.section() != section {
            section = key.section();
            text.push_str(&format!("[{section}]\n"));
        }
        text.push_str(&format!("{} = {}\n", key.short_name(), key.default));
    }
    let explicit = crate::parse(&text, base()).unwrap();
    let expected = Settings {
        content: Some(base().join("content")),
        mods: Some(base().join("mods")),
        size: Some((800, 600)),
        resolution: Some(RESOLUTION_BIG),
        camera_auto: Some(true),
        hirahira: Some(true),
        fix_position: Some(false),
        topmost: Some(false),
        audio: Some(true),
        persistence: Some(true),
        ..Settings::default()
    };
    assert_eq!(explicit, expected);
    for key in keys().iter().filter(|key| !key.default.is_empty() && !matches!(key.kind, Kind::Path)) {
        let documented: toml::Table = format!("v = {}", key.default).parse().unwrap();
        assert_eq!(key.get(&explicit).as_ref(), documented.get("v"), "{}", key.name);
    }
    assert_eq!(DEFAULT_SPEED_KEY, "F9");
    assert_eq!(DEFAULT_REPORT_KEY, "F12");
    assert_eq!(Settings::default().journal_keep, DEFAULT_JOURNAL_KEEP);
}

#[test]
fn the_generated_default_file_parses_to_the_default_settings_and_documents_every_key() {
    let text = default_settings_text();
    assert_eq!(crate::parse(&text, base()).unwrap(), Settings::default());
    for key in keys() {
        assert!(text.contains(&commented_default(key)), "{} missing from the default file", key.name);
    }
    assert!(
        text.contains("\n[display]\n") && text.contains("# Values: \"auto\" | \"vulkan\" | \"dx12\" | \"opengl\"\n")
    );
    assert!(text.lines().all(|line| line.len() <= WRAP_COLUMNS + 20 || line.starts_with("# Values")), "{text}");
}

#[test]
fn parse_cli_takes_the_plain_text_of_every_kind() {
    let value = |name: &str, text: &str| key(name).unwrap().parse_cli(text);
    assert_eq!(value("display.vsync", "on").unwrap(), Value::Boolean(true));
    assert_eq!(value("display.vsync", "false").unwrap(), Value::Boolean(false));
    assert_eq!(value("audio.volume", "40").unwrap(), Value::Integer(40));
    assert_eq!(value("game.speed", "2").unwrap(), Value::Float(2.0));
    assert_eq!(value("display.backend", "vulkan").unwrap(), Value::String("vulkan".into()));
    assert_eq!(value("paths.content", "my content/pack#1").unwrap(), Value::String("my content/pack#1".into()));
    assert_eq!(
        value("game.speed_presets", "0.5, 3,10000").unwrap(),
        Value::Array(vec![Value::Float(0.5), Value::Float(3.0), Value::Float(10000.0)])
    );
    assert_eq!(
        value("game.speed_presets", "[1, 2.5]").unwrap(),
        Value::Array(vec![Value::Float(1.0), Value::Float(2.5)])
    );
    assert_eq!(value("controls.speed_key", "q").unwrap(), Value::String("q".into()));
    assert_eq!(
        value("display.vsync", "maybe").unwrap_err().to_string(),
        "`display.vsync` must be true or false (found \"maybe\")"
    );
    assert_eq!(
        value("audio.volume", "101").unwrap_err().to_string(),
        "`audio.volume` must be an integer 0..=100 (found 101)"
    );
    assert_eq!(
        value("display.backend", "metal").unwrap_err().to_string(),
        "`display.backend` must be \"auto\", \"vulkan\", \"dx12\" or \"opengl\" (found \"metal\")"
    );
    for (name, text) in [
        ("audio.volume", "-1"),
        ("audio.volume", "x"),
        ("game.speed", "0"),
        ("game.speed", "-1"),
        ("game.speed", "inf"),
        ("game.speed", "0.0001"),
        ("game.speed_presets", "1,,2"),
        ("game.speed_presets", ""),
        ("controls.speed_key", "F13"),
        ("controls.speed_key", "F0"),
        ("controls.speed_key", "F+1"),
        ("controls.speed_key", "ab"),
        ("game.seed", "4294967296"),
        ("game.seed", "-1"),
        ("paths.content", ""),
        ("wallpaper.output", ""),
    ] {
        assert!(value(name, text).is_err(), "{name}={text}");
    }
}

#[test]
fn unknown_keys_list_their_section() {
    assert_eq!(
        unknown_key("display.x").to_string(),
        format!("unknown key `display.x`; keys of [display]: {}", section_keys("display").join(", "))
    );
    assert!(unknown_key("nope").to_string().contains("sections: paths, game"));
    assert!(unknown_key("nope.key").to_string().contains("sections: paths, game"));
    assert!(section_keys("display").contains(&"backend"));
    assert_eq!(key("display.backend").map(Key::short_name), Some("backend"));
    assert!(key("display.nope").is_none());
}
