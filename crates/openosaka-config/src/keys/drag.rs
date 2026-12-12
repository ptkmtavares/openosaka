//! The `[drag]` section of the registry: what a pointer drag does.

use super::{Key, Scope};
use crate::reload::Group;

pub(super) static KEYS: &[Key] = &[
    bool_key!(
        "drag.camera_rotation",
        Scope::Shared,
        "true",
        "A drag turns the camera (the original's circle at the window's centre). With drag.window_move off it takes the whole surface.",
        |s| s.drag.camera_rotation
    )
    .frontend(Group::Input),
    bool_key!(
        "drag.window_move",
        Scope::Window,
        "false",
        "A drag moves the window (the original's area outside the circle; the original preset turns it on). With drag.camera_rotation off it takes the whole window.",
        |s| s.drag.window_move
    )
    .frontend(Group::Input),
];
