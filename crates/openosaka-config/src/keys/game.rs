//! The `[game]` section of the registry: seed, pacing, speed, the original menu settings, autobuy and the saves.

use toml::Value;

use super::{Key, Kind, Scope, U32_MAX, as_text, as_u32, entry, milli_of, milli_value, mismatch, text_value};
use crate::reload::{Group, WorldSetting};
use crate::{Pacing, SaveName};

pub(super) static KEYS: &[Key] = &[
    entry(
        "game.seed",
        Scope::Shared,
        Kind::UInt { min: 0, max: U32_MAX },
        "integer 0..=4294967295",
        "",
        "Game RNG seed. When unset, each launch picks a random one and prints it (`--seed N` overrides).",
        |s| s.game.seed.map(|seed| Value::Integer(i64::from(seed))),
        |s, value, _| {
            s.game.seed = Some(as_u32(value)?);
            Ok(())
        },
    ),
    enum_key!(
        "game.pacing",
        Scope::Shared,
        "\"modern\" | \"original\"",
        "\"modern\"",
        "modern runs at a fixed rate whatever the frame rate; original ties the game speed to the frame rate.",
        |s| s.game.pacing,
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
        |s| Some(milli_value(s.game.speed_milli)),
        |s, value, _| {
            s.game.speed_milli = milli_of(value)?;
            Ok(())
        },
    )
    .frontend(Group::Speed),
    entry(
        "game.speed_presets",
        Scope::Shared,
        Kind::FloatList,
        "array of numbers > 0",
        "[0.5, 1.0, 5.0, 10.0, 20.0]",
        "Speed multipliers that the speed key (controls.speed_key) cycles through.",
        |s| Some(Value::Array(s.game.speed_presets.iter().map(|milli| milli_value(*milli)).collect())),
        |s, value, _| {
            let items = value.as_array().ok_or_else(|| mismatch(value))?;
            s.game.speed_presets = items.iter().map(milli_of).collect::<Result<_, _>>()?;
            Ok(())
        },
    ),
    bool_key!(
        "game.autobuy",
        Scope::Shared,
        "false",
        "Buy the shop offer without a click once the windup elapsed (needs the balance; also the ending offer).",
        |s| s.game.autobuy
    ),
    uint_key!(
        "game.autobuy_windup_ms",
        Scope::Shared,
        0,
        u32::MAX,
        "integer milliseconds",
        "5000",
        "Milliseconds the offer stays open (the shop jingle plays) before autobuy clicks.",
        u32,
        |s| s.game.autobuy_windup_ms
    ),
    bool_key!(
        "game.initialize",
        Scope::Install,
        "false",
        "The next window start begins from the original fresh state, then this key reverts to false.",
        |s| s.game.initialize
    ),
    optional_bool_key!(
        "game.hirahira",
        Scope::Shared,
        "true",
        "Controls which outfits Osaka can wear; off excludes some outfits.",
        |s| s.game.hirahira
    )
    .world(WorldSetting::Hirahira),
    bool_key!(
        "game.hidden_content",
        Scope::Shared,
        "true",
        "Osaka also plays content the original stores and never reaches (kotatsu doze and crawl, a restless night, the doorbell). Off: the original only.",
        |s| s.game.hidden_content
    ),
    optional_bool_key!(
        "game.persistence",
        Scope::Shared,
        "true",
        "Keep progress in the native profile. Headless and capture runs save only when asked on the command line.",
        |s| s.game.persistence
    ),
    entry(
        "game.save",
        Scope::Shared,
        Kind::Text,
        "a save name: lowercase letters, digits, `-` and `_`",
        "\"default\"",
        "The save that plays (`openosaka save list`, `save use NAME`). `default` is created on first use; any other must already exist.",
        |s| Some(text_value(s.game.save.as_str())),
        |s, value, _| {
            s.game.save = SaveName::new(as_text(value)?)?;
            Ok(())
        },
    ),
    enum_key!(
        "game.camera",
        Scope::Shared,
        "\"auto\" | \"manual\"",
        "\"auto\"",
        "Original CameraMode: the automatic camera, or the manual one.",
        |s| s.game.camera_auto,
        "auto" => Some(true),
        "manual" => Some(false),
    )
    .world(WorldSetting::Camera),
];
