//! The `[paths]` section of the registry: where the content, the mods and the saves live.

use super::{Key, Kind, as_text, entry, path_value};

pub(super) static KEYS: &[Key] = &[
    entry(
        "paths.content",
        Kind::Path,
        "directory path",
        "\"content\"",
        "Directory with the imported game content (`openosaka import`); a relative path resolves against this file. The only game data the runtime reads.",
        |s| path_value(&s.content),
        |s, value, base| {
            s.content = Some(base.join(as_text(value)?));
            Ok(())
        },
    ),
    entry(
        "paths.mods",
        Kind::Path,
        "directory path",
        "\"mods\"",
        "Directory with the installed mods (order.txt, <id>/ or <id>.zip sources, .built/<id>/ layers); a missing directory means no mods. When unset, `mods` next to the content directory.",
        |s| path_value(&s.mods),
        |s, value, base| {
            s.mods = Some(base.join(as_text(value)?));
            Ok(())
        },
    ),
    entry(
        "paths.saves",
        Kind::Path,
        "directory path",
        "",
        "Directory that holds the saves, one folder per save (`openosaka save list`). When unset, `saves` in the default state directory ($XDG_STATE_HOME/openosaka, Windows %LOCALAPPDATA%/OpenOsaka).",
        |s| path_value(&s.saves),
        |s, value, base| {
            s.saves = Some(base.join(as_text(value)?));
            Ok(())
        },
    ),
];
