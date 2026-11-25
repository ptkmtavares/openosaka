//! The `[game]` section of the registry: gameplay-facing choices: seed, pacing, speed, the original menu settings, autobuy and the saves.

use toml::Value;

use super::{Key, Kind, as_text, as_u32, entry, milli_of, milli_value, mismatch, text_value};
use crate::{Pacing, SaveName};

pub(super) static KEYS: &[Key] = &[
    entry(
        "game.seed",
        Kind::UInt { min: 0, max: u32::MAX as u64 },
        "integer 0..=4294967295",
        "",
        "Game RNG seed. When unset, every launch draws a fresh random seed, printed as `seed N` at start so the run can be reproduced (`--seed N` overrides).",
        |s| s.seed.map(|seed| Value::Integer(i64::from(seed))),
        |s, value, _| {
            s.seed = Some(as_u32(value)?);
            Ok(())
        },
    ),
    enum_key!(
        "game.pacing",
        "\"modern\" | \"original\"",
        "\"modern\"",
        "How the game is paced. modern runs it at its own fixed rate whatever the frame rate (240 or 2 FPS is still 1x). original binds the whole game to the frame rate: one update per presented frame, no internal limiter, so more FPS is faster and fewer is slower.",
        |s| s.pacing,
        "modern" => Pacing::Modern,
        "original" => Pacing::Original,
    ),
    entry(
        "game.speed",
        Kind::Float,
        "number > 0",
        "1.0",
        "Game speed multiplier (modern pacing only): 1 is the original rate, 2.5 is 2.5x. Audio is not stretched; a speed the CPU cannot sustain simply runs slower.",
        |s| Some(milli_value(s.speed_milli)),
        |s, value, _| {
            s.speed_milli = milli_of(value)?;
            Ok(())
        },
    ),
    entry(
        "game.speed_presets",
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
        "false",
        "Buy the shop offer without a click once the windup elapsed (needs the balance; also the ending offer).",
        |s| s.autobuy
    ),
    uint_key!(
        "game.autobuy_windup_ms",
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
        "false",
        "The next window start begins from the original fresh state instead of the saved progression, then this key reverts to false.",
        |s| s.initialize
    ),
    optional_bool_key!("game.hirahira", "true", "Original Hirahira menu setting (HirahiraMode).", |s| s.hirahira),
    optional_bool_key!(
        "game.persistence",
        "true",
        "Keep progress in the native profile; one session owns it. Headless and capture runs write a profile only when asked on the command line.",
        |s| s.persistence
    ),
    entry(
        "game.save",
        Kind::Text,
        "a save name: lowercase letters, digits, `-` and `_`",
        "\"default\"",
        "The save that plays, one of `openosaka save list`; `openosaka save use NAME` sets it. The `default` save starts from the original's fresh state when it does not exist yet; any other save must exist (`openosaka save create NAME`) so that a typo never starts a new game.",
        |s| Some(text_value(s.save.as_str())),
        |s, value, _| {
            s.save = SaveName::new(as_text(value)?)?;
            Ok(())
        },
    ),
    enum_key!(
        "game.camera",
        "\"auto\" | \"manual\"",
        "\"auto\"",
        "Original CameraMode: the automatic camera, or the manual one.",
        |s| s.camera_auto,
        "auto" => Some(true),
        "manual" => Some(false),
    ),
];
