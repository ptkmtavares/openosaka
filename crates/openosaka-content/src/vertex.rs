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

/// The static layout: position, normal, UV.
pub(crate) const STATIC_LAYOUT: VertexLayout =
    VertexLayout { stride: STATIC.1, position: 0, normal: 12, color: None, weights: None, selectors: None, uv: 24 };
/// The room layout: position, normal, RGBA colour, UV.
pub(crate) const ROOM_LAYOUT: VertexLayout =
    VertexLayout { stride: ROOM.1, position: 0, normal: 12, color: Some(24), weights: None, selectors: None, uv: 40 };

/// A skinned layout with the offsets of its weights and bone selectors.
pub(crate) struct SkinLayout {
    /// `(mask, stride)` key of the layout.
    pub(crate) key: (u32, usize),
    /// Weight lanes per vertex.
    pub(crate) lanes: u8,
    /// Byte offset of the weights.
    pub(crate) weights_at: usize,
    /// Byte offset of the four bone selectors.
    pub(crate) selectors_at: usize,
    /// The full field layout.
    pub(crate) layout: VertexLayout,
}

/// The skinned layout with `lanes` weight lanes; `None` unless that is 2, 3 or 4.
pub(crate) const fn skin_layout(lanes: usize) -> Option<SkinLayout> {
    let key = match lanes {
        2 => SKIN2,
        3 => SKIN3,
        4 => SKIN4,
        _ => return None,
    };
    let lanes = lanes as u8;
    Some(SkinLayout { key, lanes, weights_at: 24, selectors_at: 24 + 4 * lanes as usize, layout: skin(key.1, lanes) })
}

/// Layouts the renderer qualifies (`openosaka-scene` `shader_family`): Room, Static, Skin4/3/2. Type6/7 cloth
/// geometry shares the Skin2 (`0x0cc3`/56) and Skin3 (`0x0dc3`/60) layouts.
pub const fn vertex_layout(mask: u32, stride: usize) -> Option<VertexLayout> {
    match (mask, stride) {
        STATIC => Some(STATIC_LAYOUT),
        ROOM => Some(ROOM_LAYOUT),
        SKIN4 => Some(skin(stride, 4)),
        SKIN3 => Some(skin(stride, 3)),
        SKIN2 => Some(skin(stride, 2)),
        _ => None,
    }
}
