//! Math, HGA curve sampling and the persisted progression view shared by simulation, scene and saves.
//!
//! Modules: [`math`] (bit-exact SDK matrix math), [`curve`] (cached HGA curves), [`save`] (keyed item states and
//! the progression view the native save encodes). Depends on no other crate; no platform, GPU or scene code.
/// Precomputed HGA scalar curves with segment lookup and extrapolation.
pub mod curve;
/// Bit-exact SDK vector and matrix math.
pub mod math;
pub mod save;

#[derive(Debug)]
/// Error carrying a human-readable message; the message is the only payload.
pub struct CoreError(pub String);
impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for CoreError {}

/// `osakaRoot` instance scale: `0x418547ae` pushed three times at `0042e5b7/5bc/5c1`; the HGM rest scale is 1.
pub const OSAKA_ROOT_SCALE: [f32; 3] = [f32::from_bits(0x4185_47ae); 3];

/// Byte offsets of the fields inside one source vertex of a qualified `(mask, stride)` layout. All fields are
/// little-endian `f32`: position/normal are 3 floats, `color` 4, `weights` the lane count, `selectors` 4
/// (bone-register addresses: `3 * palette slot`), `uv` 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VertexLayout {
    /// Bytes between consecutive vertices.
    pub stride: usize,
    /// Byte offset of the position (3 floats).
    pub position: usize,
    /// Byte offset of the normal (3 floats).
    pub normal: usize,
    /// Byte offset of the RGBA color (4 floats), if present.
    pub color: Option<usize>,
    /// Offset and lane count (4, 3 or 2) of the explicit skin weights.
    pub weights: Option<(usize, u8)>,
    /// Byte offset of the bone-register selectors (4 floats), if present.
    pub selectors: Option<usize>,
    /// Byte offset of the UV pair (2 floats).
    pub uv: usize,
}

/// Layouts the renderer qualifies (`openosaka-scene` `shader_family`): Room, Static, Skin4/3/2. Type6/7 cloth
/// geometry shares the Skin2 (`0x0cc3`/56) and Skin3 (`0x0dc3`/60) layouts.
pub const fn vertex_layout(mask: u32, stride: usize) -> Option<VertexLayout> {
    const fn skin(stride: usize, lanes: u8) -> VertexLayout {
        let weights_end = 24 + 4 * lanes as usize;
        VertexLayout {
            stride,
            position: 0,
            normal: 12,
            color: None,
            weights: Some((24, lanes)),
            selectors: Some(weights_end),
            uv: weights_end + 16,
        }
    }
    match (mask, stride) {
        (0x0803, 32) => {
            Some(VertexLayout { stride, position: 0, normal: 12, color: None, weights: None, selectors: None, uv: 24 })
        }
        (0x0813, 48) => Some(VertexLayout {
            stride,
            position: 0,
            normal: 12,
            color: Some(24),
            weights: None,
            selectors: None,
            uv: 40,
        }),
        (0x0fc3, 64) => Some(skin(stride, 4)),
        (0x0dc3, 60) => Some(skin(stride, 3)),
        (0x0cc3, 56) => Some(skin(stride, 2)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The offsets `openosaka-render` hard-coded before the table moved here (Room, Static, Skin4/3/2 and the Dynamic 60/56 reuse).
    #[test]
    fn vertex_layout_matches_render_table() {
        let plain = |stride, color, uv| VertexLayout {
            stride,
            position: 0,
            normal: 12,
            color,
            weights: None,
            selectors: None,
            uv,
        };
        let skin = |stride, lanes: u8, selectors, uv| VertexLayout {
            stride,
            position: 0,
            normal: 12,
            color: None,
            weights: Some((24, lanes)),
            selectors: Some(selectors),
            uv,
        };
        assert_eq!(vertex_layout(0x0813, 48), Some(plain(48, Some(24), 40)));
        assert_eq!(vertex_layout(0x0803, 32), Some(plain(32, None, 24)));
        assert_eq!(vertex_layout(0x0fc3, 64), Some(skin(64, 4, 40, 56)));
        assert_eq!(vertex_layout(0x0dc3, 60), Some(skin(60, 3, 36, 52)));
        assert_eq!(vertex_layout(0x0cc3, 56), Some(skin(56, 2, 32, 48)));
        assert_eq!(vertex_layout(0x0803, 48), None);
        assert_eq!(vertex_layout(0x0801, 20), None);
    }
}
