//! The `[interface]` section of the registry: how the OpenOsaka in-game menu looks.

use super::{Key, Scope};
use crate::defaults::{MAX_MENU_DIM_PERCENT, MAX_TEXT_SIZE_PERCENT, MIN_TEXT_SIZE_PERCENT};
use crate::reload::Group;
use crate::{MenuMotion, MenuTheme};

pub(super) static KEYS: &[Key] = &[
    enum_key!(
        "interface.menu_theme",
        Scope::Window,
        "\"room\" | \"light\" | \"dark\"",
        "\"room\"",
        "Colours of the in-game menu: room follows the room clock (light from 6:00 to 18:00), light or dark.",
        |s| s.interface.menu_theme,
        "room" => MenuTheme::Room,
        "light" => MenuTheme::Light,
        "dark" => MenuTheme::Dark,
    )
    .frontend(Group::Menu),
    enum_key!(
        "interface.menu_motion",
        Scope::Window,
        "\"full\" | \"reduced\"",
        "\"full\"",
        "Movement in the in-game menu: reduced replaces turns, pops and flights with fades or nothing.",
        |s| s.interface.menu_motion,
        "full" => MenuMotion::Full,
        "reduced" => MenuMotion::Reduced,
    )
    .frontend(Group::Menu),
    uint_key!(
        "interface.menu_dim",
        Scope::Window,
        0,
        MAX_MENU_DIM_PERCENT,
        "integer 0..=60",
        "35",
        "How much the room darkens behind the in-game menu, in percent.",
        u8,
        |s| s.interface.menu_dim
    )
    .frontend(Group::Menu),
    uint_key!(
        "interface.text_size",
        Scope::Window,
        MIN_TEXT_SIZE_PERCENT as u64,
        MAX_TEXT_SIZE_PERCENT,
        "integer 55..=130",
        "100",
        "Text size of the in-game menu, in percent.",
        u8,
        |s| s.interface.text_size
    )
    .frontend(Group::Menu),
    bool_key!(
        "interface.key_hints",
        Scope::Window,
        "true",
        "Show the key hints at the foot of the in-game menu.",
        |s| s.interface.key_hints
    )
    .frontend(Group::Menu),
    bool_key!(
        "interface.item_stickers",
        Scope::Window,
        "true",
        "Show a picture of each shop item in the in-game menu; off shows the symbol of its class. A mod's picture always shows.",
        |s| s.interface.item_stickers
    )
    .frontend(Group::Menu),
];
