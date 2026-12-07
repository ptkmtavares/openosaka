use openosaka_content::{ClipMask, ContentError, ContentStore};
use openosaka_scene::scene::{CameraProjection, FAR_PLANE, FOV_FACTOR, NEAR_PLANE};

/// Steady main-camera projection for a canvas: the vertical field of view is the fixed quantity and the aspect is the
/// canvas width over its height. The `viewport` is always the original canvas, never the window: display fit changes
/// only the renderer's clip-space scale. Source: 0x409e45, 0x4530a2-0x4530c3.
pub(super) fn projection((width, height): (u32, u32)) -> CameraProjection {
    CameraProjection { fov_factor: FOV_FACTOR, aspect: width as f32 / height as f32, near: NEAR_PLANE, far: FAR_PLANE }
}

/// Why a window or canvas size is unavailable.
#[derive(Debug)]
pub enum CanvasError {
    /// `WindowConfig` is not one of the decoded values.
    UnsupportedConfig(i32),
    /// `Window&Clip` needs a square canvas.
    NotSquare {
        /// The refused canvas width.
        width: u32,
        /// The refused canvas height.
        height: u32,
    },
    /// The content has no usable `ui/clip_<size>` mask.
    ClipMask {
        /// The side of the square canvas.
        size: u32,
        /// Why the content could not supply the mask.
        source: ContentError,
    },
}

impl std::fmt::Display for CanvasError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedConfig(config) => {
                write!(f, "WindowConfig {config} has no decoded client size (supported: 0, 1, 2)")
            }
            Self::NotSquare { width, height } => write!(f, "Window&Clip needs a square canvas, got {width}x{height}"),
            Self::ClipMask { size, source } => write!(f, "Window&Clip needs ui/clip_{size}: {source}"),
        }
    }
}

impl std::error::Error for CanvasError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ClipMask { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Client size of the `Window&Clip` (`WindowMode` 0) branch: the square 640, 800 and 1200 canvases whose clipper masks
/// are `clipper_640_640`, `clipper_800_800` and `clipper_1200_1200`. Without `clip` it is [`window_size`]. Source:
/// 0045a550.
pub fn window_size_for(window_config: i32, clip: bool) -> Result<(u32, u32), CanvasError> {
    if !clip {
        return window_size(window_config);
    }
    match window_config {
        0 => Ok((640, 640)),
        1 => Ok((800, 800)),
        2 => Ok((1200, 1200)),
        other => Err(CanvasError::UnsupportedConfig(other)),
    }
}

/// The `Window&Clip` mask of a clipped square `canvas` from the content's `ui/clip_<size>`. A missing or malformed
/// mask is an explicit error: there is no substitute shape.
pub fn clip_mask(store: &ContentStore, canvas: (u32, u32)) -> Result<ClipMask, CanvasError> {
    if canvas.0 != canvas.1 {
        return Err(CanvasError::NotSquare { width: canvas.0, height: canvas.1 });
    }
    store.load_clip_mask(canvas.0).map_err(|source| CanvasError::ClipMask { size: canvas.0, source })
}

/// Native client size from `tsu_han.cfg` `WindowConfig` (value index 1) in the windowed (`WindowMode` 1/2)
/// rectangular table; the clipped square table is [`window_size_for`].
pub fn window_size(window_config: i32) -> Result<(u32, u32), CanvasError> {
    match window_config {
        0 => Ok((640, 480)),
        1 => Ok((800, 600)),
        2 => Ok((1280, 1024)),
        other => Err(CanvasError::UnsupportedConfig(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The original passes the canvas width over its height as the aspect (4:3 at `WindowConfig` 0 and 1, 1.25 at 2);
    /// the vertical field of view is the fixed quantity, whatever the window.
    #[test]
    fn projection_aspect_is_the_canvas_ratio_per_window_config() {
        let wide = projection(window_size(0).unwrap());
        for config in 0..=2 {
            let (width, height) = window_size(config).unwrap();
            let steady = projection((width, height));
            assert_eq!(steady.aspect, width as f32 / height as f32, "WindowConfig {config}");
            assert_eq!(
                (steady.fov_factor, steady.near, steady.far),
                (wide.fov_factor, wide.near, wide.far),
                "WindowConfig {config}: the field of view and the clip planes do not depend on the window"
            );
        }
    }

    #[test]
    fn the_size_tables_map_each_window_config_and_clip_to_its_canvas() {
        let rows = [
            (0, false, (640, 480)),
            (1, false, (800, 600)),
            (2, false, (1280, 1024)),
            (0, true, (640, 640)),
            (1, true, (800, 800)),
            (2, true, (1200, 1200)),
        ];
        for (config, clip, expected) in rows {
            assert_eq!(window_size_for(config, clip).unwrap(), expected, "WindowConfig {config}, clip {clip}");
        }
        assert_eq!(window_size(1).unwrap(), (800, 600));
    }

    #[test]
    fn an_unknown_window_config_and_a_non_square_clip_canvas_are_refused() {
        for clip in [false, true] {
            assert!(matches!(window_size_for(3, clip), Err(CanvasError::UnsupportedConfig(3))));
        }
        assert!(matches!(window_size(-1), Err(CanvasError::UnsupportedConfig(-1))));
        assert_eq!(
            CanvasError::UnsupportedConfig(3).to_string(),
            "WindowConfig 3 has no decoded client size (supported: 0, 1, 2)"
        );
        assert_eq!(
            CanvasError::NotSquare { width: 640, height: 480 }.to_string(),
            "Window&Clip needs a square canvas, got 640x480"
        );
    }
}
