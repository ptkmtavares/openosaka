//! The `[controls]` section of the registry: what drives each input. Every key takes a binding (a key, a mouse button
//! or the wheel, after optional `ctrl+`, `alt+`, `shift+`) or `off`.

use super::Key;

pub(super) static KEYS: &[Key] = &[
    binding_key!("controls.exit_key", "\"Escape\"", "Closes the window and saves (window mode).", |s| s.controls.exit),
    binding_key!("controls.menu_key", "\"mouse:right\"", "Opens the in-game menu (window mode).", |s| s.controls.menu),
    binding_key!(
        "controls.camera_key",
        "\"mouse:left\"",
        "Held, a drag turns the camera; in the window's move area the same drag moves the window. Also the wallpaper's.",
        |s| s.controls.camera
    ),
    binding_key!(
        "controls.shop_key",
        "\"mouse:left\"",
        "Buys the TV shop offer under the cursor. May equal controls.camera_key. Also the wallpaper's.",
        |s| s.controls.shop
    ),
    binding_key!(
        "controls.zoom_key",
        "\"wheel\"",
        "Zooms the camera: the wheel, a notch being a step, optionally with ctrl+, alt+ or shift+. Also the wallpaper's.",
        |s| s.controls.zoom
    ),
    binding_key!("controls.shift_key", "\"Shift\"", "While held, the camera's shift state (window mode).", |s| s
        .controls
        .shift),
    binding_key!(
        "controls.speed_key",
        "\"F9\"",
        "Jumps to the next speed preset above the current speed, wrapping to the first (window mode, modern pacing only).",
        |s| s.controls.speed
    ),
    bool_key!(
        "controls.zoom_invert",
        "false",
        "Reverses the wheel: it zooms the other way (window and wallpaper).",
        |s| s.controls.zoom_inverted
    ),
    binding_key!(
        "controls.report_key",
        "\"F12\"",
        "Marks a bug moment in the session journal with a screenshot, for `openosaka report` (window mode).",
        |s| s.controls.report
    ),
];
