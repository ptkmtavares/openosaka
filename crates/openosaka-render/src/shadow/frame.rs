//! The `ShadowFrame` uniform the scene shader and the moving casters' depth pass read, and the constants the shaders
//! take from Rust. Each is described here once: the shaders get their text from this file and never repeat a number.

use std::fmt::Write as _;

use super::{
    casters::Receiver,
    shell::MAX_RIGID_VIEWS,
    views::{MOVING_TILES, View},
};

/// The rows of `ShadowFrame` before its views, in order, with their WGSL types: the light's position; the camera's
/// position; the counts (the views of the casters that stand still, which come first, then all the views); and where
/// the occlusion volume sits (its origin, then one over its size, so `(position - origin) * scale` is a texture
/// coordinate).
const HEADER: [(&str, &str); 5] =
    [("light", "vec4f"), ("eye", "vec4f"), ("counts", "vec4u"), ("ao_origin", "vec4f"), ("ao_scale", "vec4f")];
const ROW_LIGHT: usize = 0;
const ROW_EYE: usize = 1;
const ROW_COUNTS: usize = 2;
const ROW_AO_ORIGIN: usize = 3;
const ROW_AO_SCALE: usize = 4;
/// Rows of `ShadowFrame` before its views.
const HEADER_ROWS: usize = HEADER.len();
/// Rows of one view, after the cones of all of them: three from a world position to the view, how it stores depth, and
/// its tile.
const ROWS_PER_VIEW: usize = 5;
/// The views a frame can have.
const MAX_VIEWS: usize = MAX_RIGID_VIEWS + MOVING_TILES.len();
/// The row of the first view, after the header and a cone for each view.
const ROW_VIEWS: usize = HEADER_ROWS + MAX_VIEWS;
/// Bytes of the frame's `ShadowFrame`: the header rows, the cones, then the views. The depth passes read all of it.
pub(crate) const SHADOW_FRAME_BYTES: u64 = ((ROW_VIEWS + ROWS_PER_VIEW * MAX_VIEWS) * 16) as u64;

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

    pub(crate) fn set_light(&mut self, [x, y, z]: [f32; 3]) {
        self.set_floats(ROW_LIGHT, [x, y, z, 0.0]);
    }

    pub(crate) fn set_eye(&mut self, position: [f32; 3]) {
        self.set_floats(ROW_EYE, [position[0], position[1], position[2], 0.0]);
    }

    pub(crate) fn set_ambient(&mut self, origin: [f32; 3], scale: [f32; 3]) {
        self.set_floats(ROW_AO_ORIGIN, [origin[0], origin[1], origin[2], 0.0]);
        self.set_floats(ROW_AO_SCALE, [scale[0], scale[1], scale[2], 0.0]);
    }

    /// The views of the casters that stand still, then those of the moving ones, and their counts.
    pub(crate) fn set_views(&mut self, rigid: &[View], moving: &[View]) {
        self.set_words(ROW_COUNTS, [rigid.len() as u32, (rigid.len() + moving.len()) as u32, 0, 0]);
        for (index, view) in rigid.iter().chain(moving).enumerate() {
            self.set_floats(HEADER_ROWS + index, view.cone);
            let [x, y, depth] = view.rows;
            for (offset, row) in [x, y, depth, view.fit, view.tile.map(|texel| texel as f32)].into_iter().enumerate() {
                self.set_floats(ROW_VIEWS + ROWS_PER_VIEW * index + offset, row);
            }
        }
    }
}

/// The declarations of `CasterView` and `ShadowFrame`, generated from [`HEADER`].
fn frame_declarations() -> String {
    let mut text = String::from(
        "// A view of the light fitted to one group of casters: rows from a world position to the view, whose x and y\n\
         // over the depth reach one at its edges. The map stores `fit.x + fit.y / depth`, and a texel is `fit.z` room\n\
         // units wide per unit of depth. `tile` is the corner and the size of its rectangle in the atlas, in texels.\n\
         struct CasterView {\n    x: vec4f,\n    y: vec4f,\n    depth: vec4f,\n    fit: vec4f,\n    tile: vec4f,\n}\n\n\
         struct ShadowFrame {\n",
    );
    for (name, ty) in HEADER {
        let _ = writeln!(text, "    {name}: {ty},");
    }
    // Apart from the views, so a pixel that rejects a view reads one row of it.
    let _ = writeln!(
        text,
        "    // Per view, the axis of the cone around it from the light and the cosine of its half angle."
    );
    let _ = writeln!(text, "    cones: array<vec4f, {MAX_VIEWS}>,");
    let _ = writeln!(text, "    views: array<CasterView, {MAX_VIEWS}>,\n}}");
    text
}

/// Fills the placeholders of a shader that reads the shadow frame or the draw words: the frame's declarations and the
/// number of the deforming receivers.
pub(crate) fn inject(source: &str) -> String {
    source
        .replace("__SHADOW_FRAME__", &frame_declarations())
        .replace("__DEFORMING_RECEIVER__", &Receiver::Deforming.kind().to_string())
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
        // The header rows, the cones, then the rows of `CasterView`, which the declaration lists once.
        assert_eq!(fields, HEADER_ROWS + 1 + ROWS_PER_VIEW);
        assert!(text.contains(&format!("array<CasterView, {MAX_VIEWS}>")));
        assert!(!inject(crate::shadow::SCENE_SHADOWS_SHADER).replace("__SAMPLE_SOURCE__", "").contains("__"));
    }

    #[test]
    fn the_views_that_stand_still_come_before_the_moving_ones() {
        let view = |mark: f32| View { rows: [[mark; 4]; 3], fit: [0.0; 4], cone: [-mark; 4], tile: [1, 2, 3, 4] };
        let mut frame = FrameBytes::new();
        frame.set_views(&[view(1.0), view(2.0)], &[view(3.0)]);
        let word = |row: usize, lane: usize| {
            let at = row * 16 + lane * 4;
            u32::from_ne_bytes([frame.bytes[at], frame.bytes[at + 1], frame.bytes[at + 2], frame.bytes[at + 3]])
        };
        assert_eq!([word(ROW_COUNTS, 0), word(ROW_COUNTS, 1)], [2, 3]);
        for (index, mark) in [1.0, 2.0, 3.0].into_iter().enumerate() {
            assert_eq!(f32::from_bits(word(HEADER_ROWS + index, 0)), -mark, "the cone");
            let first = ROW_VIEWS + ROWS_PER_VIEW * index;
            assert_eq!(f32::from_bits(word(first, 0)), mark);
            assert_eq!(f32::from_bits(word(first + 4, 3)), 4.0, "the tile's height");
        }
    }
}
