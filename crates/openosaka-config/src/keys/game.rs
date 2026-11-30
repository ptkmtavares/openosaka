//! The `[game]` section of the registry: gameplay-facing choices: seed, pacing, speed, the original menu settings, autobuy and the saves.

use toml::Value;

use super::{Key, Kind, Scope, as_text, as_u32, entry, milli_of, milli_value, mismatch, text_value};
use crate::{Pacing, SaveName};

pub(super) static KEYS: &[Key] = &[
    entry(
        "game.seed",
        Scope::Shared,
        Kind::UInt { min: 0, max: u32::MAX as u64 },
        "integer 0..=4294967295",
        "",
        "Game RNG seed. When unset, each launch picks a random one and prints it (`--seed N` overrides).",
        |s| s.seed.map(|seed| Value::Integer(i64::from(seed))),
        |s, value, _| {
            s.seed = Some(as_u32(value)?);
            Ok(())
        },
    ),
    enum_key!(
        "game.pacing",
        Scope::Shared,
        "\"modern\" | \"original\"",
        "\"modern\"",
        "modern runs at a fixed rate whatever the frame rate; original ties the game speed to the frame rate.",
        |s| s.pacing,
        "modern" => Pacing::Modern,
        "original" => Pacing::Original,
    ),
    entry(
        "game.speed",
        Scope::Shared,
        Kind::Float,
        "number > 0",
        "1.0",
        "Game speed multiplier (modern pacing only): 1 is the original rate. Audio is not stretched.",
        |s| Some(milli_value(s.speed_milli)),
        |s, value, _| {
            s.speed_milli = milli_of(value)?;
            Ok(())
        },
    ),
    entry(
        "game.speed_presets",
        Scope::Shared,
        Kind::FloatList,
        "array of numbers > 0",
        "[0.5, 1.0, 2.0, 4.0, 10.0]",
        "Speed multipliers that the speed key (controls.speed_key) cycles through.",
        |s| Some(Value::Array(s.speed_presets.iter().map(|milli| milli_value(*milli)).collect())),
        |s, value, _| {
            let items = value.as_array().ok_or_else(|| mismatch(value))?;
            s.speed_presets = items.iter().map(milli_of).collect::<Result<_, _>>()?;
            Ok(())
        },
    ),
    bool_key!(
        "game.autobuy",
        Scope::Shared,
        "false",
        "Buy the shop offer without a click once the windup elapsed (needs the balance; also the ending offer).",
        |s| s.autobuy
    ),
    uint_key!(
        "game.autobuy_windup_ms",
        Scope::Shared,
        0,
        u32::MAX as u64,
        "integer milliseconds",
        "5000",
        "Milliseconds the offer stays open (the shop jingle plays) before autobuy clicks.",
        u32,
        |s| s.autobuy_windup_ms
    ),
    bool_key!(
        "game.initialize",
        Scope::Install,
        "false",
        "The next window start begins from the original fresh state, then this key reverts to false.",
        |s| s.initialize
    ),
    optional_bool_key!(
        "game.hirahira",
        Scope::Shared,
        "true",
        "Controls which outfits Osaka can wear; off excludes some outfits.",
        |s| s.hirahira
    ),
    bool_key!(
        "game.hidden_content",
        Scope::Shared,
        "true",
        "Osaka also plays content the original stores and never reaches (a kotatsu doze, a clean wake-up, sitting at the desk). Off plays only what the original played.",
        |s| s.hidden_content
    ),
    optional_bool_key!(
        "game.persistence",
        Scope::Shared,
        "true",
        "Keep progress in the native profile. Headless and capture runs save only when asked on the command line.",
        |s| s.persistence
    ),
    entry(
        "game.save",
        Scope::Shared,
        Kind::Text,
        "a save name: lowercase letters, digits, `-` and `_`",
        "\"default\"",
        "The save that plays (`openosaka save list`, `save use NAME`). `default` is created on first use; any other must already exist.",
        |s| Some(text_value(s.save.as_str())),
        |s, value, _| {
            s.save = SaveName::new(as_text(value)?)?;
            Ok(())
        },
    ),
    enum_key!(
        "game.camera",
        Scope::Shared,
        "\"auto\" | \"manual\"",
        "\"auto\"",
        "Original CameraMode: the automatic camera, or the manual one.",
        |s| s.camera_auto,
        "auto" => Some(true),
        "manual" => Some(false),
    ),
];
