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

use std::collections::HashMap;

use crate::original::hga::{Hga, HgaCurve};
use openosaka_core::curve::CachedCurve;

/// The precomputed curve of an HGA scalar curve: its `(duration, delta, base)` segments in source order.
pub fn cached_curve<'a>(curve: &HgaCurve<'a>) -> Result<CachedCurve<'a>, SourceError> {
    CachedCurve::from_segments(
        curve.name,
        curve.segments.iter().map(|segment| (segment.duration, segment.delta, segment.base)),
    )
    .map_err(|source| SourceError::Curve { offset: curve.offset, source })
}

/// Period of one HGA group: `f32(last.start + last.duration)` shared by its curves (the rule the simulation applies
/// to the imported clip, `openosaka_sim::controller::group_period`). `None` if the group is missing or its curves
/// disagree.
pub fn hga_group_period(hga: &Hga<'_>, group: &str) -> Option<f32> {
    let group = hga.groups.iter().find(|candidate| candidate.name == group)?;
    let mut control_lookup = HashMap::with_capacity(hga.controls.len());
    for (i, control) in hga.controls.iter().enumerate() {
        control_lookup.entry(control.name).or_insert(i);
    }
    let mut curve_lookup = HashMap::with_capacity(hga.curves.len());
    for (i, curve) in hga.curves.iter().enumerate() {
        curve_lookup.entry(curve.name).or_insert(i);
    }
    let mut period = None;
    for control_name in &group.control_names {
        let &control_idx = control_lookup.get(*control_name)?;
        let control = &hga.controls[control_idx];
        let &curve_idx = curve_lookup.get(control.curve)?;
        let total = hga.curves[curve_idx].segments.iter().fold(0.0f32, |start, segment| start + segment.duration);
        match period {
            None => period = Some(total),
            Some(existing) if existing.to_bits() == total.to_bits() => {}
            Some(_) => return None,
        }
    }
    period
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
