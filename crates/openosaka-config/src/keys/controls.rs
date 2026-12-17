//! The `[controls]` section of the registry: bindings and camera input preferences.

use super::{Key, Scope};
use crate::CameraSensitivity;
use crate::reload::Group;

pub(super) static KEYS: &[Key] = &[
    binding_key!("controls.exit_key", Scope::Window, "\"Escape\"", "Closes the window and saves.", |s| s.controls.exit)
        .frontend(Group::Input),
    binding_key!("controls.menu_key", Scope::Window, "\"mouse:right\"", "Opens the in-game menu.", |s| s.controls.menu)
        .frontend(Group::Input),
    binding_key!(
        "controls.camera_key",
        Scope::Shared,
        "\"mouse:left\"",
        "Held, a drag turns the camera; in the window's move area the same drag moves the window (see drag.*).",
        |s| s.controls.camera
    )
    .frontend(Group::Input),
    enum_key!(
        "controls.camera_sensitivity",
        Scope::Shared,
        "\"relative\" | \"original\"",
        "\"relative\"",
        "relative scales camera drag to the surface size; original uses raw pointer motion.",
        |s| s.controls.camera_sensitivity,
        "relative" => CameraSensitivity::Relative,
        "original" => CameraSensitivity::Original,
    )
    .frontend(Group::Input),
    binding_key!(
        "controls.shop_key",
        Scope::Shared,
        "\"mouse:left\"",
        "Buys the TV shop offer under the cursor. May equal controls.camera_key.",
        |s| s.controls.shop
    )
    .frontend(Group::Input),
    binding_key!(
        "controls.zoom_key",
        Scope::Shared,
        "\"wheel\"",
        "Zooms the camera: the wheel, a notch being a step, optionally with ctrl+, alt+ or shift+.",
        |s| s.controls.zoom
    )
    .frontend(Group::Input),
    binding_key!("controls.shift_key", Scope::Window, "\"Shift\"", "While held, the camera's shift state.", |s| s
        .controls
        .shift)
    .frontend(Group::Input),
    binding_key!(
        "controls.speed_key",
        Scope::Window,
        "\"F9\"",
        "Jumps to the next speed preset above the current speed, wrapping to the first (modern pacing only).",
        |s| s.controls.speed
    )
    .frontend(Group::Input),
    bool_key!("controls.zoom_invert", Scope::Shared, "false", "Reverses the wheel: it zooms the other way.", |s| s
        .controls
        .zoom_inverted)
    .frontend(Group::Input),
    binding_key!(
        "controls.back_key",
        Scope::Window,
        "\"Escape\"",
        "Goes back in the in-game menu: closes a bubble, the sheet or the shelf, then the menu. A keyboard key; Backspace also goes back.",
        |s| s.controls.back
    )
    .frontend(Group::Menu),
    binding_key!(
        "controls.peek_key",
        Scope::Window,
        "\"P\"",
        "Held, the in-game menu fades so that the room shows through. A keyboard key.",
        |s| s.controls.peek
    )
    .frontend(Group::Menu),
    binding_key!(
        "controls.search_key",
        Scope::Window,
        "\"/\"",
        "Moves the in-game menu's focus to the search field. A keyboard key.",
        |s| s.controls.search
    )
    .frontend(Group::Menu),
    binding_key!(
        "controls.report_key",
        Scope::Window,
        "\"F12\"",
        "Marks a bug moment in the session journal with a screenshot, for `openosaka report`.",
        |s| s.controls.report
    )
    .frontend(Group::Input),
];
