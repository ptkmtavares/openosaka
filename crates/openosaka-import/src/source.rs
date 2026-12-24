//! Reading the original game's packs: the verified model/texture/animation catalog and `SourcePacks`, the sound
//! pack catalog and WAV members, and HGA curves as `CachedCurve`s. Only the importer (and its tests) reads the
//! original game; nothing here is reachable from the runtime crates.
pub mod catalog;
mod packs;
pub(crate) mod price_glyphs;
pub mod sound_catalog;
mod sound_pack;
mod wav;

pub use packs::{DecodedPack, SourceError, SourcePacks};
pub use sound_pack::{decode_pack_bytes, load_members, members_from_pack};
pub use wav::parse_member;

use crate::original::hga::HgaCurve;
use openosaka_core::curve::CachedCurve;

/// The precomputed curve of an HGA scalar curve: its `(duration, delta, base)` segments in source order.
pub fn cached_curve<'a>(curve: &HgaCurve<'a>) -> Result<CachedCurve<'a>, SourceError> {
    CachedCurve::from_segments(
        curve.name,
        curve.segments.iter().map(|segment| (segment.duration, segment.delta, segment.base)),
    )
    .map_err(|source| SourceError::Curve { offset: curve.offset, source })
}

#[cfg(test)]
mod tests {
    use super::sound_catalog::SOUND00;

    #[test]
    fn every_cue_member_is_in_sound00() {
        for (key, member) in openosaka_content::CUES.iter() {
            assert!(SOUND00.spans.iter().any(|span| span.name == *member), "{key}: {member} not in sound00");
        }
    }
}
