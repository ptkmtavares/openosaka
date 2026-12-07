//! The original mouse cursors. `00426ef0` loads a five-entry table (`00508768`: `IDC_ARROW`, then `CURSOR` 138, 139,
//! 141, 140); `00427a60` picks the entry from the interaction class of `00459bf0` and `00427b60` forces the
//! window-move / rotate entry while a drag holds the capture:
//!
//! | class | meaning (CONFIRMED static) | cursor |
//! |---|---|---|
//! | 0 | ending camera override, or pointer over the open panel | arrow |
//! | 3 | TV shop open and the cursor on the buy box (`0044ddc0`, `00426860`) | `PAY` (141) |
//! | 2 | inside the circle of radius `0.35 * min(width, height)` about the client centre | rotate arrow (139); a drag orbits the camera |
//! | 1 | elsewhere (including outside the open panel) | move arrows (138); a drag moves the window; arrow while Fix is on (LIKELY: `[this+0x3c]` is the Fix flag) |
//!
//! Class 4 (cursor 140, a face) is selected by `00427a60` but no code path of `00459bf0` returns it: not loaded.
use openosaka_config::DragSettings;
use openosaka_content::ContentStore;
use winit::{
    event_loop::ActiveEventLoop,
    window::{Cursor, CursorIcon, CustomCursor},
};

/// Radius of the camera-orbit circle as a fraction of the smaller client side. Source: 00459bf0.
const CAMERA_RADIUS: f64 = 0.35;

/// Interaction class under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Region {
    /// Class 0.
    Inert,
    /// Class 1: the window can be dragged.
    Window,
    /// Class 2: the camera can be orbited.
    Camera,
    /// Class 3: the TV buy box.
    Shop,
}

/// Determines the interaction region with the two halves of the window switchable (`[drag]`). `client` is the window's
/// client size and `position` the cursor in the same pixels. `inert` means the ending or open panel takes precedence.
/// When only one drag operation is enabled it takes the whole window; when neither is, only the shop reacts.
/// Source: 00459bf0.
pub(crate) fn region(
    inert: bool,
    shop_hit: bool,
    position: (f64, f64),
    client: (u32, u32),
    drag: DragSettings,
) -> Region {
    if inert {
        return Region::Inert;
    }
    if shop_hit {
        return Region::Shop;
    }
    match (drag.camera_rotation, drag.window_move) {
        (true, true) => {
            let (w, h) = (f64::from(client.0), f64::from(client.1));
            let radius = CAMERA_RADIUS * w.min(h);
            let (dx, dy) = (position.0 - 0.5 * w, position.1 - 0.5 * h);
            if dx * dx + dy * dy < radius * radius { Region::Camera } else { Region::Window }
        }
        (true, false) => Region::Camera,
        (false, true) => Region::Window,
        (false, false) => Region::Inert,
    }
}

/// The cursor shown for a region; a camera drag keeps the rotate arrow wherever the pointer goes.
pub(crate) fn shape(region: Region, fixed: bool, rotating: bool) -> Shape {
    match region {
        _ if rotating => Shape::Rotate,
        Region::Inert => Shape::Arrow,
        Region::Window if fixed => Shape::Arrow,
        Region::Window => Shape::Move,
        Region::Camera => Shape::Rotate,
        Region::Shop => Shape::Pay,
    }
}

/// Cursor image selected for an interaction class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// Default arrow.
    Arrow,
    /// Window movement cursor.
    Move,
    /// Camera orbit cursor.
    Rotate,
    /// Shop purchase cursor.
    Pay,
}

/// The original images (move, rotate, pay).
pub(crate) struct Cursors {
    custom: [CustomCursor; 3],
}

impl Cursors {
    /// The imported `CURSOR` 138 (move), 139 (rotate) and 141 (pay): `ui/cursor_move`, `ui/cursor_rotate` and
    /// `ui/cursor_pay` with their hotspots.
    pub(crate) fn load(event_loop: &ActiveEventLoop, content: &ContentStore) -> Result<Self, String> {
        let make = |name: &str| -> Result<CustomCursor, String> {
            let cursor = content.load_cursor(name).map_err(|error| format!("{name}: {error}"))?;
            let (width, height) = (u16::try_from(cursor.width), u16::try_from(cursor.height));
            let (Ok(width), Ok(height)) = (width, height) else { return Err(format!("{name}: cursor too large")) };
            let source = CustomCursor::from_rgba(cursor.rgba, width, height, cursor.hotspot.0, cursor.hotspot.1)
                .map_err(|error| format!("{name}: {error}"))?;
            Ok(event_loop.create_custom_cursor(source))
        };
        Ok(Self { custom: [make("cursor_move")?, make("cursor_rotate")?, make("cursor_pay")?] })
    }

    /// Returns the platform cursor for the selected image.
    pub(crate) fn get(&self, shape: Shape) -> Cursor {
        let index = match shape {
            Shape::Arrow => return CursorIcon::Default.into(),
            Shape::Move => 0,
            Shape::Rotate => 1,
            Shape::Pay => 2,
        };
        Cursor::Custom(self.custom[index].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENT: (u32, u32) = (1280, 1024);
    const BOTH: DragSettings = DragSettings { camera_rotation: true, window_move: true };

    #[test]
    fn circle_of_the_original_radius_splits_camera_from_window() {
        // radius 0.35 * 1024 = 358.4 about (640, 512)
        assert_eq!(region(false, false, (640.0, 512.0), CLIENT, BOTH), Region::Camera);
        assert_eq!(region(false, false, (640.0 + 358.0, 512.0), CLIENT, BOTH), Region::Camera);
        assert_eq!(region(false, false, (640.0 + 359.0, 512.0), CLIENT, BOTH), Region::Window);
        assert_eq!(region(false, false, (0.0, 0.0), CLIENT, BOTH), Region::Window);
    }

    /// The half that stays on takes the whole window, centre and corner alike; with both off only the shop reacts.
    #[test]
    fn the_half_left_on_takes_the_whole_window() {
        let check = |camera_rotation, window_move, expected| {
            let drag = DragSettings { camera_rotation, window_move };
            for position in [(640.0, 512.0), (0.0, 0.0)] {
                assert_eq!(region(false, false, position, CLIENT, drag), expected, "{drag:?} at {position:?}");
            }
            assert_eq!(region(false, true, (0.0, 0.0), CLIENT, drag), Region::Shop, "{drag:?}");
            assert_eq!(region(true, true, (0.0, 0.0), CLIENT, drag), Region::Inert, "{drag:?}");
        };
        check(true, false, Region::Camera);
        check(false, true, Region::Window);
        check(false, false, Region::Inert);
    }

    #[test]
    fn ending_wins_over_the_shop_and_the_shop_over_the_circle() {
        assert_eq!(region(true, true, (640.0, 512.0), CLIENT, BOTH), Region::Inert);
        assert_eq!(region(false, true, (640.0, 512.0), CLIENT, BOTH), Region::Shop);
    }

    #[test]
    fn fix_stops_the_move_cursor_and_a_drag_keeps_the_rotate_arrow() {
        assert_eq!(shape(Region::Window, false, false), Shape::Move);
        assert_eq!(shape(Region::Window, true, false), Shape::Arrow);
        assert_eq!(shape(Region::Window, false, true), Shape::Rotate);
        assert_eq!(shape(Region::Shop, false, false), Shape::Pay);
        assert_eq!(shape(Region::Inert, false, false), Shape::Arrow);
    }
}
