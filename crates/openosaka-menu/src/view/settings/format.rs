//! How the settings page words a value: units, fixed choices and the `settings.toml` line.

use egui::Color32;
use openosaka_config::keys::{Control, Key};

use crate::{model, tokens::Palette};

/// A fixed choice of a numeric setting: the value as the registry accepts it, and its label.
pub(super) type NumberChoice = (&'static str, &'static str);

/// Numeric settings the page offers as pills, not a slider or a field, with the choices and labels of the menu
/// design (`game.speed`, `frame.*`, `graphics.anisotropy`, `interface.text_size`). Source: the menu design.
pub(super) fn number_choices(name: &str) -> Option<&'static [NumberChoice]> {
    Some(match name {
        "frame.battery_fps" => &[("15", "15"), ("20", "20"), ("30", "30"), ("60", "60"), ("0", "None")],
        "frame.latency" => &[("1", "1"), ("2", "2"), ("3", "3")],
        "graphics.anisotropy" => &[("1", "Off"), ("2", "2×"), ("4", "4×"), ("8", "8×"), ("16", "16×")],
        "interface.text_size" => &[
            ("50", "50%"),
            ("60", "60%"),
            ("70", "70%"),
            ("85", "85%"),
            ("100", "100%"),
            ("115", "115%"),
            ("130", "130%"),
        ],
        _ => return None,
    })
}

/// Numbers the page edits with a field and two buttons, not pills: the frame cap, in whole frames, and the speed.
pub(super) fn is_stepper(name: &str) -> bool {
    matches!(name, "frame.max_fps" | "game.speed")
}

/// Lowest value the buttons of a stepper reach; the field takes any value the registry accepts.
fn stepper_floor(name: &str) -> f64 {
    if name == "game.speed" { 0.5 } else { 10.0 }
}

/// The value one press of a stepper's button leads to. The speed moves by a half up to 2, by 1 up to 10 and by 5
/// beyond; the frame cap by 10, and from no cap (0) to 30.
pub(super) fn stepped(name: &str, value: f64, up: bool) -> f64 {
    let floor = stepper_floor(name);
    let next = if name == "game.speed" {
        let step = match (up, value) {
            (true, v) if v < 2.0 => 0.5,
            (false, v) if v <= 2.0 => 0.5,
            (true, v) if v < 10.0 => 1.0,
            (false, v) if v <= 10.0 => 1.0,
            _ => 5.0,
        };
        let moved = if up { value + step } else { value - step };
        (moved * 1000.0).round() / 1000.0
    } else if up && value == 0.0 {
        30.0
    } else if up {
        value + 10.0
    } else {
        value - 10.0
    };
    next.max(floor)
}

/// Whether a press of a stepper's button in this direction changes the value.
pub(super) fn can_step(name: &str, value: f64, up: bool) -> bool {
    (stepped(name, value, up) - value).abs() > 1e-9 && (up || value > 0.0)
}

/// A number as the field of a stepper shows it: without a trailing `.0`.
pub(super) fn number_text(n: f64) -> String {
    n.to_string()
}

/// The unit after the field of a stepper.
pub(super) fn unit(name: &str, value: f64) -> &'static str {
    match (name, value == 0.0) {
        ("game.speed", _) => "×",
        ("frame.max_fps", true) => "no cap",
        _ => "fps",
    }
}

/// A TOML number as a float.
pub(super) fn number(value: &toml::Value) -> Option<f64> {
    value.as_float().or_else(|| value.as_integer().map(|n| n as f64))
}

/// Whether `text` and `choice` name the same number.
pub(super) fn same_number(text: &str, choice: &str) -> bool {
    matches!((text.parse::<f64>(), choice.parse::<f64>()), (Ok(a), Ok(b)) if (a - b).abs() < 1e-9)
}

/// The text of a value as the page shows it: with units and the labels of fixed choices.
pub(super) fn display_value(k: &Key, value: Option<&toml::Value>) -> String {
    let Some(value) = value else { return "Default".to_owned() };
    let Some(n) = number(value) else { return model::summary(k, Some(value)) };
    if let Some(choices) = number_choices(k.name)
        && let Some((_, label)) = choices.iter().find(|(v, _)| same_number(&n.to_string(), v))
    {
        return (*label).to_owned();
    }
    match k.name {
        "game.speed" => format!("{n}×"),
        "frame.max_fps" if n == 0.0 => "None".to_owned(),
        "frame.max_fps" => format!("{n} fps"),
        "audio.volume"
        | "graphics.sharpen"
        | "color.brightness"
        | "color.ui_brightness"
        | "color.contrast"
        | "color.saturation"
        | "interface.menu_dim"
        | "interface.text_size" => format!("{n}%"),
        "graphics.render_scale" => format!("{n:.2}×"),
        "color.gamma" => format!("{n:.2}"),
        "graphics.mipmap_bias" => format!("{n:+.2}"),
        "window.startup_hud_ms" | "game.autobuy_windup_ms" => format!("{:.1} s", n / 1000.0),
        "wallpaper.idle_pause_s" if n == 0.0 => "Never".to_owned(),
        "wallpaper.idle_pause_s" => format!("{:.0} min", n / 60.0),
        _ => model::summary(k, Some(value)),
    }
}

/// The step of the slider's buttons: the step of each range in the menu design.
pub(super) fn slider_step(k: &Key) -> f64 {
    match k.name {
        "audio.volume"
        | "graphics.sharpen"
        | "color.brightness"
        | "color.ui_brightness"
        | "color.contrast"
        | "color.saturation"
        | "interface.menu_dim" => 5.0,
        "graphics.mipmap_bias" => 0.25,
        "window.startup_hud_ms" | "game.autobuy_windup_ms" => 500.0,
        "wallpaper.idle_pause_s" => 60.0,
        _ if matches!(k.control(), Control::UInt { .. }) => 1.0,
        _ => 0.05,
    }
}

/// The range of a slider, or `None` when the setting is edited as text. The menu design limits a few counts the registry
/// leaves wide (`window.startup_hud_ms`, `game.autobuy_windup_ms`, `wallpaper.idle_pause_s`). Source: the menu design.
pub(super) fn slider_range(k: &Key) -> Option<(f32, f32)> {
    match (k.name, k.control()) {
        ("window.startup_hud_ms", _) => Some((0.0, 10_000.0)),
        ("game.autobuy_windup_ms", _) => Some((0.0, 30_000.0)),
        ("wallpaper.idle_pause_s", _) => Some((0.0, 3_600.0)),
        (_, Control::Scale { min, max } | Control::SignedScale { min, max }) => Some((min, max)),
        (_, Control::UInt { min, max }) if max <= 1000 => Some((min as f32, max as f32)),
        _ => None,
    }
}

/// Who reads a setting, in the words of the menu design.
pub(super) fn scope_label(k: &Key) -> &'static str {
    match k.scope.as_str() {
        "shared" => "Window and wallpaper",
        "window" => "Window only",
        "wallpaper" => "Wallpaper only",
        _ => "Whole installation",
    }
}

/// The `settings.toml` line of a setting as coloured parts: key, value (string, number, boolean) or an unset comment.
pub(super) fn code_parts(k: &Key, value: Option<&toml::Value>, p: &Palette) -> Vec<(String, Color32)> {
    let unset = if matches!(k.control(), Control::Text | Control::Path) {
        value.is_none_or(|v| v.as_str().is_some_and(str::is_empty))
    } else {
        value.is_none() && k.default.is_empty()
    };
    if unset {
        return vec![(format!("# {} unset", k.name), p.ink)];
    }
    let mut parts = vec![(k.name.to_owned(), p.ink), (" = ".to_owned(), p.ink)];
    match value {
        Some(string @ toml::Value::String(_)) => parts.push((string.to_string(), p.sage)),
        Some(toml::Value::Boolean(b)) => parts.push((b.to_string(), p.crimson)),
        Some(toml::Value::Array(items)) => {
            parts.push(("[".to_owned(), p.ink));
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    parts.push((", ".to_owned(), p.ink));
                }
                parts.push((item.to_string(), p.info));
            }
            parts.push(("]".to_owned(), p.ink));
        }
        Some(other) => parts.push((other.to_string(), p.info)),
        None => parts.push((k.default.to_owned(), p.ink)),
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens;
    use openosaka_config::keys::key;

    fn check_display(name: &str, value: toml::Value, expected: &str) {
        let setting = key(name).expect("registry key");
        assert_eq!(display_value(setting, Some(&value)), expected, "{name}");
    }

    #[test]
    fn values_carry_their_units() {
        check_display("audio.volume", toml::Value::Integer(70), "70%");
        check_display("game.speed", toml::Value::Float(0.5), "0.5×");
        check_display("game.speed", toml::Value::Float(3.0), "3×");
        check_display("frame.max_fps", toml::Value::Integer(0), "None");
        check_display("graphics.render_scale", toml::Value::Float(1.0), "1.00×");
        check_display("graphics.mipmap_bias", toml::Value::Float(-1.0), "-1.00");
        check_display("wallpaper.idle_pause_s", toml::Value::Integer(0), "Never");
        check_display("wallpaper.idle_pause_s", toml::Value::Integer(300), "5 min");
    }

    #[test]
    fn the_buttons_of_a_stepper_move_by_what_the_number_calls_for() {
        let check = |name: &str, from: f64, up: bool, to: f64| assert_eq!(stepped(name, from, up), to, "{name} {from}");
        check("game.speed", 1.0, true, 1.5);
        check("game.speed", 2.0, true, 3.0);
        check("game.speed", 2.0, false, 1.5);
        check("game.speed", 10.0, true, 15.0);
        check("game.speed", 10.0, false, 9.0);
        check("game.speed", 0.5, false, 0.5);
        check("frame.max_fps", 60.0, true, 70.0);
        check("frame.max_fps", 60.0, false, 50.0);
        check("frame.max_fps", 0.0, true, 30.0);
        assert!(!can_step("game.speed", 0.5, false), "a button at its floor does nothing");
        assert!(!can_step("frame.max_fps", 0.0, false), "no cap has nothing below it");
        assert!(can_step("frame.max_fps", 10.0, true));
    }

    #[test]
    fn code_line_colours_each_kind_of_value() {
        let p = &tokens::LIGHT;
        for (name, value, colour) in [
            ("display.resolution", toml::Value::String("big".into()), p.sage),
            ("audio.enabled", toml::Value::Boolean(true), p.crimson),
            ("audio.volume", toml::Value::Integer(50), p.info),
        ] {
            let setting = key(name).expect("registry key");
            let parts = code_parts(setting, Some(&value), p);
            assert_eq!(parts.last().map(|(_, c)| *c), Some(colour), "{name}");
        }
        let seed = key("game.seed").expect("registry key");
        assert_eq!(code_parts(seed, None, p)[0].0, "# game.seed unset");
    }

    #[test]
    fn a_string_on_the_code_line_is_valid_toml() {
        let setting = key("paths.content").expect("registry key");
        for text in [r"C:\Users\me\content", "say \"hi\"", "plain", "tab\there"] {
            let value = toml::Value::String(text.into());
            let line: String =
                code_parts(setting, Some(&value), &tokens::LIGHT).into_iter().map(|(part, _)| part).collect();
            let parsed: toml::Table =
                toml::from_str(&line).unwrap_or_else(|error| panic!("`{line}` is not TOML: {error}"));
            let read = parsed.get("paths").and_then(|paths| paths.get("content")).and_then(toml::Value::as_str);
            assert_eq!(read, Some(text), "`{line}` reads back as the value it shows");
        }
    }

    #[test]
    fn every_choice_is_worded_with_a_capital_in_the_list_and_bindings_are_read_as_words() {
        let shown = |name: &str, word: &str| {
            display_value(key(name).expect("registry key"), Some(&toml::Value::String(word.into())))
        };
        for k in openosaka_config::keys::keys() {
            if let Control::Choice(words) = k.control() {
                for word in words {
                    let text = shown(k.name, word);
                    assert!(text.starts_with(|c: char| !c.is_lowercase()), "{} {word} reads `{text}`", k.name);
                }
            }
        }
        for (name, word, expected) in [
            ("graphics.gpu", "auto", "Auto"),
            ("graphics.gpu", "NVIDIA GeForce", "NVIDIA GeForce"),
            ("window.splash", "openosaka", "OpenOsaka"),
            ("window.splash", "/home/a/mambo.png", "mambo.png"),
            ("wallpaper.output", "all", "All screens"),
            ("controls.menu_key", "mouse:right", "Right button"),
            ("controls.zoom_key", "wheel", "Wheel"),
            ("controls.speed_key", "ctrl+shift+F9", "Ctrl+Shift+F9"),
            ("controls.shop_key", "off", "Off"),
        ] {
            assert_eq!(shown(name, word), expected, "{name} {word}");
        }
    }
}
