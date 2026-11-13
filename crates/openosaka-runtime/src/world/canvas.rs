use openosaka_content::{ClipMask, ContentStore};
use openosaka_scene::scene::CameraProjection;

/// Vertical field-of-view factor of the steady main camera: binary32 `0x3989421d` (caller `0x409e45`, owner field `+2c8`).
const FOV_FACTOR: f32 = f32::from_bits(0x3989_421d);
/// Near clip plane of the steady main camera: binary32 `0x42c80000` = 100.
const NEAR_PLANE: f32 = f32::from_bits(0x42c8_0000);
/// Far clip plane of the steady main camera: binary32 `0x461c4000` = 10000.
const FAR_PLANE: f32 = f32::from_bits(0x461c_4000);

/// Steady main-camera projection (caller `0x409e45`, owner fields `+2c8/+28c/+298/+29c`): fov factor,
/// aspect, near 100, far 10000. CONFIRMED (Runtime, original-aspect run): the
/// original passes aspect = canvas W/H (`0x4530a2`-`0x4530c3`): 4:3 (`0x3faaaaab`) at `WindowConfig`
/// 0/1 and 1.25 (`0x3fa00000`) at 2; the vertical FOV is the fixed quantity. The `viewport` here is
/// always the original canvas, never the window: `fit=expand` widens only the renderer.
pub(super) fn projection((width, height): (u32, u32)) -> CameraProjection {
    CameraProjection { fov_factor: FOV_FACTOR, aspect: width as f32 / height as f32, near: NEAR_PLANE, far: FAR_PLANE }
}

/// Client size of the `Window&Clip` (`WindowMode` 0) branch (`0045a550` true): the square 640, 800 and 1200
/// canvases whose clipper masks are `clipper_640_640`, `clipper_800_800` and `clipper_1200_1200`.
pub fn window_size_for(window_config: i32, clip: bool) -> Result<(u32, u32), String> {
    if !clip {
        return window_size(window_config);
    }
    match window_config {
        0 => Ok((640, 640)),
        1 => Ok((800, 800)),
        2 => Ok((1200, 1200)),
        other => Err(format!("WindowConfig {other} has no decoded client size (supported: 0, 1, 2)")),
    }
}

/// The `Window&Clip` mask of a clipped square `canvas` from the content's `ui/clip_<size>`. A missing or malformed
/// mask is an explicit error: there is no substitute shape.
pub fn clip_mask(store: &ContentStore, canvas: (u32, u32)) -> Result<ClipMask, String> {
    if canvas.0 != canvas.1 {
        return Err(format!("Window&Clip needs a square canvas, got {}x{}", canvas.0, canvas.1));
    }
    store.load_clip_mask(canvas.0).map_err(|error| format!("Window&Clip needs ui/clip_{}: {error}", canvas.0))
}

/// Native client size from `tsu_han.cfg` `WindowConfig` (value index 1), using the windowed getter
/// (`WindowMode` 1/2: the rectangular table; the clipped square table is [`window_size_for`]).
pub fn window_size(window_config: i32) -> Result<(u32, u32), String> {
    match window_config {
        0 => Ok((640, 480)),
        1 => Ok((800, 600)),
        2 => Ok((1280, 1024)),
        other => Err(format!("WindowConfig {other} has no decoded client size (supported: 0, 1, 2)")),
    }
}
