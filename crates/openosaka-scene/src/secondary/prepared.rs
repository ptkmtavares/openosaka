//! The finished output of a garment that a prepared scene retains, and the blend between two of them.
use std::sync::Arc;

/// Immutable complete cloth output retained by a prepared source frame.
#[derive(Clone)]
pub struct PreparedCloth {
    output_vertices: Arc<Vec<u8>>,
}

impl PreparedCloth {
    /// A garment output sharing `output_vertices` (no copy).
    pub(super) fn new(output_vertices: Arc<Vec<u8>>) -> Self {
        Self { output_vertices }
    }

    /// Deformed vertex bytes of the garment, in its source vertex layout.
    pub fn output_vertices(&self) -> &[u8] {
        self.output_vertices.as_slice()
    }
}

impl PreparedCloth {
    /// Whether `blend_into` can mix `self` with `to`: equal sizes, whole f32 words.
    #[expect(clippy::manual_is_multiple_of, reason = "bit-exact source arithmetic: keep the original form")]
    pub(crate) fn blendable(&self, to: &Self) -> bool {
        let len = self.output_vertices.len();
        len == to.output_vertices.len() && len % 4 == 0
    }

    /// Whether `self` and `other` are the very same shared output buffer (a scene's `cloth` is its first `cloths` entry).
    pub(crate) fn same_output(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.output_vertices, &other.output_vertices)
    }

    /// Writes into `out` the vertices `t` of the way from `self` to `to`: every 4-byte word that differs is mixed as
    /// an f32 (only positions and normals change between two outputs of one garment), every equal word is kept
    /// exactly. Requires `blendable`. Reuses `out`'s buffer unless it is shared.
    pub(crate) fn blend_into(&self, to: &Self, t: f32, out: &mut Self) {
        let (a, b) = (self.output_vertices.as_slice(), to.output_vertices.as_slice());
        if Arc::get_mut(&mut out.output_vertices).is_none() {
            out.output_vertices = Arc::new(Vec::with_capacity(b.len()));
        }
        let mixed = Arc::make_mut(&mut out.output_vertices);
        mixed.resize(b.len(), 0);
        // The exponent bits of an f32: all set for an infinity or a NaN.
        const F32_EXPONENT: u32 = 0x7F80_0000;
        // Per word, compared as bits and selected without a branch, so that the loop vectorises (the same bits as a
        // branch per word, five times faster): equal and non-finite words pass through, the others are mixed.
        let (a, _) = a.as_chunks::<4>();
        let (b, _) = b.as_chunks::<4>();
        let (words, _) = mixed.as_chunks_mut::<4>();
        let keep = 1.0 - t;
        for ((word, x), y) in words.iter_mut().zip(a).zip(b) {
            let (bits_x, bits_y) = (u32::from_le_bytes(*x), u32::from_le_bytes(*y));
            let mixed_bits = (f32::from_bits(bits_x) * keep + f32::from_bits(bits_y) * t).to_bits();
            let finite = (bits_x & F32_EXPONENT != F32_EXPONENT) & (bits_y & F32_EXPONENT != F32_EXPONENT);
            let bits = if (bits_x == bits_y) | !finite { bits_y } else { mixed_bits };
            *word = bits.to_le_bytes();
        }
    }
}
