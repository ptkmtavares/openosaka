//! The `[paths]` section of the registry: where the content, the mods and the saves live.

use super::{Key, Kind, Scope, as_text, entry, path_value};

pub(super) static KEYS: &[Key] = &[
    entry(
        "paths.content",
        Scope::Install,
        Kind::Path,
        "directory path",
        "\"content\"",
        "Directory with the imported game content (`openosaka import`); relative paths resolve against this file.",
        |s| path_value(s.content.as_deref()),
        |s, value, base| {
            s.content = Some(base.join(as_text(value)?));
            Ok(())
        },
    ),
    entry(
        "paths.mods",
        Scope::Install,
        Kind::Path,
        "directory path",
        "\"mods\"",
        "Directory with the installed mods; a missing one means no mods. When unset, `mods` next to the content directory.",
        |s| path_value(s.mods.as_deref()),
        |s, value, base| {
            s.mods = Some(base.join(as_text(value)?));
            Ok(())
        },
    ),
    entry(
        "paths.saves",
        Scope::Install,
        Kind::Path,
        "directory path",
        "",
        "Directory that holds the saves. When unset, `saves` in the default state directory.",
        |s| path_value(s.saves.as_deref()),
        |s, value, base| {
            s.saves = Some(base.join(as_text(value)?));
            Ok(())
        },
    ),
];
