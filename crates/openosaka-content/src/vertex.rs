//! The source vertex layouts a model's geometry may use: field offsets inside one vertex of a qualified `(mask, stride)`.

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

/// Static geometry key: mask `0x0803`, stride 32 bytes. Source: HGM geometry records.
pub(crate) const STATIC: (u32, usize) = (0x0803, 32);
/// Room geometry key: mask `0x0813`, stride 48 bytes. Source: HGM geometry records.
pub(crate) const ROOM: (u32, usize) = (0x0813, 48);
/// Two-weight skin geometry key: mask `0x0cc3`, stride 56 bytes. Source: HGM geometry records.
pub(crate) const SKIN2: (u32, usize) = (0x0cc3, 56);
/// Three-weight skin geometry key: mask `0x0dc3`, stride 60 bytes. Source: HGM geometry records.
pub(crate) const SKIN3: (u32, usize) = (0x0dc3, 60);
/// Four-weight skin geometry key: mask `0x0fc3`, stride 64 bytes. Source: HGM geometry records.
pub(crate) const SKIN4: (u32, usize) = (0x0fc3, 64);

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
        STATIC => {
            Some(VertexLayout { stride, position: 0, normal: 12, color: None, weights: None, selectors: None, uv: 24 })
        }
        ROOM => Some(VertexLayout {
            stride,
            position: 0,
            normal: 12,
            color: Some(24),
            weights: None,
            selectors: None,
            uv: 40,
        }),
        SKIN4 => Some(skin(stride, 4)),
        SKIN3 => Some(skin(stride, 3)),
        SKIN2 => Some(skin(stride, 2)),
        _ => None,
    }
}
