//! The bounds the model reader enforces: a model file is a mod's input and hostile until it is proven, so every count
//! is checked against one of these before anything is allocated from it.

/// Vertices of one mesh: the runtime indexes with `u16`.
pub(super) const MAX_VERTICES: usize = 65_535;
/// Indices of one primitive.
pub(super) const MAX_INDICES: usize = 4 << 20;
pub(super) const MAX_NODES: usize = 100_000;
pub(super) const MAX_MESHES: usize = 10_000;
/// Longest `extras.openosaka` the reader parses when it is a String (what Blender exports): 1 MiB of JSON, far over any real
/// descriptor, so a hostile string cannot make the reader allocate without bound.
pub(super) const MAX_EXTRAS_JSON: usize = 1 << 20;
pub(super) const MAX_PRIMITIVES: usize = 100_000;
/// Vertices and indices over the whole model: accessors may all point at the same bytes, so the file size does not
/// bound what a model expands to.
pub(super) const MAX_TOTAL_VERTICES: usize = 2 << 20;
pub(super) const MAX_TOTAL_INDICES: usize = 8 << 20;
pub(super) const MAX_MATERIALS: usize = 10_000;
pub(super) const MAX_IMAGES: usize = 1_024;
pub(super) const MAX_BUFFERS: usize = 64;
/// The most joints a skin may have (`JOINTS_0` is `u16`).
pub(super) const MAX_JOINTS: usize = 65_535;
/// The shader constant block holds this many palette matrices (`openosaka-content`'s `MAX_PALETTE_JOINTS`).
pub(super) const MAX_PALETTE: usize = 28;
/// The largest glTF `byteStride` (glTF 2.0 caps it at 252 bytes, a multiple of 4 below the 256-byte limit).
pub(super) const MAX_BYTE_STRIDE: usize = 252;
