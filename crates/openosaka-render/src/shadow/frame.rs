//! The `ShadowFrame` uniform the scene shader and the moving casters' depth pass read, and the constants the shaders
//! take from Rust. Each is described here once: the shaders get their text from this file and never repeat a number.

use std::fmt::Write as _;

use super::{
    casters::Receiver,
    crop::{ATLAS_TILES, Crop, FACES},
    views::{MAX_VIEWS, View, view_tile},
};

/// The rows of `ShadowFrame` before its views, in order, with their WGSL types: the light's position and the emitter
/// radius; the camera's position; the counts (whether the rigid map has casters, the view count, a bit per view holding
/// skinned or cloth casters, a bit per view holding parts of the actor's own model); and where the occlusion volume sits
/// (its origin, then one over its size, so `(position - origin) * scale` is a texture coordinate).
const HEADER: [(&str, &str); 5] =
    [("light", "vec4f"), ("eye", "vec4f"), ("counts", "vec4u"), ("ao_origin", "vec4f"), ("ao_scale", "vec4f")];
const ROW_LIGHT: usize = 0;
const ROW_EYE: usize = 1;
const ROW_COUNTS: usize = 2;
const ROW_AO_ORIGIN: usize = 3;
const ROW_AO_SCALE: usize = 4;
/// Rows of `ShadowFrame` before its crops.
const HEADER_ROWS: usize = HEADER.len();
/// The row of the first crop: one row per face of the rigid atlas, the crop's centre then its scale.
const ROW_CROPS: usize = HEADER_ROWS;
/// Rows of `ShadowFrame` before its views.
const VIEW_ROWS: usize = ROW_CROPS + FACES;
/// Bytes of the frame's `ShadowFrame`: the header rows, the crops, then four rows per view (the sphere the view
/// frames, then rows from a world position to the view). The views' depth pass reads all of it.
pub(crate) const SHADOW_FRAME_BYTES: u64 = ((VIEW_ROWS + 4 * MAX_VIEWS) * 16) as u64;

/// The bytes of one frame's `ShadowFrame`, which the presenter groups copy into their frame buffers.
pub(crate) struct FrameBytes {
    bytes: [u8; SHADOW_FRAME_BYTES as usize],
}

impl FrameBytes {
    pub(crate) fn new() -> Self {
        Self { bytes: [0; SHADOW_FRAME_BYTES as usize] }
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    fn row(&mut self, row: usize) -> &mut [u8] {
        &mut self.bytes[row * 16..row * 16 + 16]
    }

    fn set_floats(&mut self, row: usize, values: [f32; 4]) {
        for (slot, value) in self.row(row).as_chunks_mut::<4>().0.iter_mut().zip(values) {
            *slot = value.to_ne_bytes();
        }
    }

    fn set_words(&mut self, row: usize, values: [u32; 4]) {
        for (slot, value) in self.row(row).as_chunks_mut::<4>().0.iter_mut().zip(values) {
            *slot = value.to_ne_bytes();
        }
    }

    pub(crate) fn set_light(&mut self, position: [f32; 3], radius: f32) {
        self.set_floats(ROW_LIGHT, [position[0], position[1], position[2], radius]);
    }

    pub(crate) fn set_eye(&mut self, position: [f32; 3]) {
        self.set_floats(ROW_EYE, [position[0], position[1], position[2], 0.0]);
    }

    /// Whether the rigid map has casters, and the frame's views: their count and, per view, whether it holds skinned or
    /// cloth casters and whether it holds parts of the actor's own model.
    pub(crate) fn set_counts(&mut self, rigid: bool, views: &[View]) {
        let mask = |held: fn(&View) -> bool| {
            views.iter().enumerate().fold(0, |mask, (i, view)| mask | (u32::from(held(view)) << i))
        };
        let words = [u32::from(rigid), views.len() as u32, mask(|view| view.deforming), mask(|view| view.actor)];
        self.set_words(ROW_COUNTS, words);
    }

    pub(crate) fn set_ambient(&mut self, origin: [f32; 3], scale: [f32; 3]) {
        self.set_floats(ROW_AO_ORIGIN, [origin[0], origin[1], origin[2], 0.0]);
        self.set_floats(ROW_AO_SCALE, [scale[0], scale[1], scale[2], 0.0]);
    }

    /// Where the rigid casters fall in each face of the atlas.
    pub(crate) fn set_crops(&mut self, crops: &[Crop; FACES]) {
        for (face, crop) in crops.iter().enumerate() {
            self.set_floats(ROW_CROPS + face, crop.row());
        }
    }

    /// The views, the unused ones empty.
    pub(crate) fn set_views(&mut self, views: &[View; MAX_VIEWS]) {
        for (index, view) in views.iter().enumerate() {
            let first = VIEW_ROWS + 4 * index;
            self.set_floats(first, view.bounds);
            for (offset, rows) in view.rows.into_iter().enumerate() {
                self.set_floats(first + 1 + offset, rows);
            }
        }
    }
}

/// The declarations of `CasterView` and `ShadowFrame`, generated from [`HEADER`].
fn frame_declarations() -> String {
    let mut text = String::from(
        "// A view of the light fitted to one group of moving casters: the sphere it frames, then rows from a world\n\
         // position to the view. x and y at the view's edges are one; depth is the distance along the view.\n\
         struct CasterView {\n    bounds: vec4f,\n    x: vec4f,\n    y: vec4f,\n    depth: vec4f,\n}\n\n\
         struct ShadowFrame {\n",
    );
    for (name, ty) in HEADER {
        let _ = writeln!(text, "    {name}: {ty},");
    }
    let _ = writeln!(text, "    crops: array<vec4f, {FACES}>,");
    let _ = writeln!(text, "    views: array<CasterView, {MAX_VIEWS}>,\n}}");
    text
}

/// The tiles of the rigid atlas as a WGSL private array, from [`ATLAS_TILES`]: each face's corner and size in texels.
fn atlas_tiles() -> String {
    let tiles: Vec<String> =
        ATLAS_TILES.iter().map(|[x, y, width, height]| format!("vec4f({x}.0, {y}.0, {width}.0, {height}.0)")).collect();
    format!("var<private> ATLAS_TILES: array<vec4f, {FACES}> = array<vec4f, {FACES}>({});", tiles.join(", "))
}

/// The tiles of the views as a WGSL private array, from [`view_tile`].
fn view_tiles() -> String {
    let tiles: Vec<String> = (0..MAX_VIEWS as u32)
        .map(|index| {
            let (x, y, size) = view_tile(index);
            format!("vec3f({x}.0, {y}.0, {size}.0)")
        })
        .collect();
    format!("var<private> VIEW_TILES: array<vec3f, {MAX_VIEWS}> = array<vec3f, {MAX_VIEWS}>({});", tiles.join(", "))
}

/// Fills the placeholders of a shader that reads the shadow frame or the draw words: the frame's declarations, the
/// tiles of the views and of the rigid atlas, and the numbers of the receiver kinds.
pub(crate) fn inject(source: &str) -> String {
    source
        .replace("__SHADOW_FRAME__", &frame_declarations())
        .replace("__VIEW_TILES__", &view_tiles())
        .replace("__ATLAS_TILES__", &atlas_tiles())
        .replace("__KIND_MASK__", &((1u32 << Receiver::KIND_BITS) - 1).to_string())
        .replace("__ACTOR_SHIFT__", &Receiver::KIND_BITS.to_string())
        .replace("__DEFORMING_RECEIVER__", &Receiver::Deforming.kind().to_string())
        .replace("__MOVED_RECEIVER__", &Receiver::Moved.kind().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_the_packer_writes_are_the_rows_the_shaders_declare() {
        for (row, name) in [
            (ROW_LIGHT, "light"),
            (ROW_EYE, "eye"),
            (ROW_COUNTS, "counts"),
            (ROW_AO_ORIGIN, "ao_origin"),
            (ROW_AO_SCALE, "ao_scale"),
        ] {
            assert_eq!(HEADER[row].0, name);
        }
        let text = frame_declarations();
        let fields = text.lines().filter(|line| line.starts_with("    ") && line.contains("vec")).count();
        // The header rows, then the four fields of `CasterView`, which the declaration lists once, and the crops.
        assert_eq!(fields, HEADER_ROWS + 4 + 1);
        assert!(text.contains(&format!("crops: array<vec4f, {FACES}>")));
        assert!(text.contains(&format!("array<CasterView, {MAX_VIEWS}>")));
    }

    #[test]
    fn the_packer_writes_counts_as_words_and_floats_as_floats() {
        let mut frame = FrameBytes::new();
        let view = |deforming, actor| View { deforming, actor, ..View::default() };
        frame.set_counts(true, &[view(true, false), view(false, true), view(true, true)]);
        frame.set_light([1.0, 2.0, 3.0], 16.0);
        let word = |row: usize, lane: usize| {
            let at = row * 16 + lane * 4;
            u32::from_ne_bytes([frame.bytes[at], frame.bytes[at + 1], frame.bytes[at + 2], frame.bytes[at + 3]])
        };
        assert_eq!(
            [word(ROW_COUNTS, 0), word(ROW_COUNTS, 1), word(ROW_COUNTS, 2), word(ROW_COUNTS, 3)],
            [1, 3, 0b101, 0b110]
        );
        assert_eq!(f32::from_bits(word(ROW_LIGHT, 3)), 16.0);
    }

    #[test]
    fn the_injected_tiles_are_the_tiles_of_the_views() {
        let text = view_tiles();
        for index in 0..MAX_VIEWS as u32 {
            let (x, y, size) = view_tile(index);
            assert!(text.contains(&format!("vec3f({x}.0, {y}.0, {size}.0)")), "{text}");
        }
        assert!(
            !inject("__SHADOW_FRAME__ __VIEW_TILES__ __ATLAS_TILES__ __KIND_MASK__ __ACTOR_SHIFT__").contains("__")
        );
    }
}
