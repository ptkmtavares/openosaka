//! `mod clip dump`: a clip of the content as a clip file.

use super::{COMPONENTS, SECTIONS, is_rotation, load, open};
use crate::Result;
use crate::modpack::reject;
use openosaka_content::anim::{ClipGroup, ScalarTrack, TargetKind};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;

/// How far apart two values may be, relative to their size, and still be the same key: the rounding of `base + delta`.
const SAME_VALUE: f32 = 1e-6;

/// What [`dump_clip`] wrote.
#[derive(Debug)]
pub struct DumpedClip {
    /// The clip, spelled as the content spells it.
    pub clip: String,
    /// Its length in frames at 60 Hz.
    pub period: f32,
    /// Targets the file lists.
    pub targets: usize,
}

/// Writes the clip `name` of the content the game plays (the base and the applied mods) to `file`, which must not
/// exist.
///
/// # Errors
///
/// The content does not open or has no such clip, the clip drives a value a clip file cannot name, or `file` cannot be
/// created.
pub fn dump_clip(content_dir: &Path, mods_dir: &Path, name: &str, file: &Path) -> Result<DumpedClip> {
    let (opened, resolution) = open(content_dir, mods_dir)?;
    let clip = load(resolution.content(&opened), name)?;
    let (text, targets) = write_clip(&clip)?;
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(file);
    written
        .and_then(|mut out| out.write_all(text.as_bytes()))
        .map_err(|e| reject(format!("{}: {e}", file.display())))?;
    Ok(DumpedClip { clip: clip.name, period: clip.period, targets })
}

/// The `[frame, value]` keys of a track, in the file's units.
fn keys(track: &ScalarTrack) -> Vec<(f32, f32)> {
    let degrees = track.target_kind == TargetKind::Node && is_rotation(track.component);
    let unit = |value: f32| if degrees { f64::from(value).to_degrees() as f32 } else { value };
    let mut keys: Vec<(f32, f32)> = Vec::with_capacity(track.segments.len() + 1);
    let mut start = 0.0f32;
    for segment in &track.segments {
        let end = start + segment.duration;
        let from = unit(segment.base);
        let to = unit(segment.base + segment.delta);
        if !keys.last().is_some_and(|&(at, value)| at == start && same(value, from)) {
            push_key(&mut keys, (start, from));
        }
        push_key(&mut keys, (end, to));
        start = end;
    }
    keys
}

/// Appends a key, dropping the one before it when the two around it already say its value.
fn push_key(keys: &mut Vec<(f32, f32)>, key: (f32, f32)) {
    if let [.., before, last] = keys.as_slice()
        && same(before.1, last.1)
        && same(last.1, key.1)
    {
        keys.pop();
    }
    keys.push(key);
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() <= SAME_VALUE * a.abs().max(1.0)
}

/// The clip file of `clip` and how many targets it lists, one component per line.
fn write_clip(clip: &ClipGroup) -> Result<(String, usize)> {
    let mut text = format!("{{\n  \"period\": {}", clip.period);
    let mut targets = 0;
    for (kind, section, _) in SECTIONS {
        // Targets in the clip's order, each with its components in the order of `COMPONENTS`.
        let mut names: Vec<&str> = Vec::new();
        let mut curves: BTreeMap<(&str, usize), Vec<(f32, f32)>> = BTreeMap::new();
        for track in clip.tracks.iter().filter(|track| track.target_kind == kind) {
            let Some(slot) = COMPONENTS.iter().position(|&(k, _, n)| k == kind && n == track.component) else {
                return Err(reject(format!(
                    "clip `{}` drives component {} of `{}`, which a clip file cannot name",
                    clip.name, track.component, track.target
                )));
            };
            if !names.contains(&track.target.as_str()) {
                names.push(&track.target);
            }
            curves.insert((&track.target, slot), keys(track));
        }
        if names.is_empty() {
            continue;
        }
        targets += names.len();
        let _ = write!(text, ",\n  \"{section}\": {{");
        for (n, name) in names.iter().enumerate() {
            let comma = if n == 0 { "" } else { "," };
            let _ = write!(text, "{comma}\n    {}: {{", Value::from(*name));
            let own = curves.range((*name, 0)..=(*name, COMPONENTS.len()));
            for (c, (&(_, slot), keys)) in own.enumerate() {
                let comma = if c == 0 { "" } else { "," };
                let _ = write!(text, "{comma}\n      \"{}\": ", COMPONENTS[slot].1);
                write_value(&mut text, keys);
            }
            text.push_str("\n    }");
        }
        text.push_str("\n  }");
    }
    text.push_str("\n}\n");
    Ok((text, targets))
}

fn write_value(text: &mut String, keys: &[(f32, f32)]) {
    if let Some(&(_, first)) = keys.first()
        && keys.iter().all(|&(_, value)| same(value, first))
    {
        let _ = write!(text, "{first}");
        return;
    }
    text.push('[');
    for (i, (frame, value)) in keys.iter().enumerate() {
        let comma = if i == 0 { "" } else { ", " };
        let _ = write!(text, "{comma}[{frame}, {value}]");
    }
    text.push(']');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::PLAIN_NODE_TARGET;
    use crate::modpack::anim_in::keyed_segments;
    use crate::modpack::clip::keys::{Ease, Reader, lower};
    use openosaka_content::Places;
    use openosaka_content::anim::CurveSegment;
    use openosaka_core::curve::CachedCurve;

    fn track(component: u32, segments: &[[f32; 3]]) -> ScalarTrack {
        ScalarTrack {
            target: "head".into(),
            target_kind: TargetKind::Node,
            target_type: PLAIN_NODE_TARGET,
            component,
            curve_name: format!("head.{component}"),
            segments: segments.iter().map(|&[duration, delta, base]| CurveSegment { duration, delta, base }).collect(),
        }
    }

    fn sample(segments: &[[f32; 3]], frame: f32) -> f32 {
        CachedCurve::from_segments("t", segments.iter().map(|&[duration, delta, base]| (duration, delta, base)))
            .unwrap()
            .sample(frame)
    }

    #[test]
    fn a_dumped_curve_compiles_back_to_the_values_it_had() {
        // A rise, a jump, a hold and a fall; rotations go through degrees.
        let segments = [[30.0, 0.5, -0.25], [30.0, 0.0, 1.5], [40.0, -1.5, 1.5]];
        let clip =
            ClipGroup { name: "nod".into(), period: 100.0, tracks: vec![track(3, &segments), track(1, &segments)] };
        let (text, targets) = write_clip(&clip).unwrap();
        assert_eq!(targets, 1);
        let file: Value = serde_json::from_str(&text).unwrap();
        for (name, rotation) in [("rx", true), ("ty", false)] {
            let places = Places::default();
            let reader = Reader { places: &places, ease: Ease::Linear, period: 100.0 };
            let keys: Vec<(f32, f32)> = lower(&reader.scalar(&file["nodes"]["head"][name], name).unwrap(), 0.0)
                .into_iter()
                .map(|(frame, value)| (frame as f32, if rotation { value.to_radians() as f32 } else { value as f32 }))
                .collect();
            let back = keyed_segments(name, &keys, 100.0).unwrap();
            for frame in 0..=100 {
                let (was, is) = (sample(&segments, frame as f32), sample(&back, frame as f32));
                assert!((was - is).abs() < 1e-6, "{name} at {frame}: {was} became {is}\n{text}");
            }
        }
    }

    #[test]
    fn a_value_that_holds_still_is_written_as_one_number() {
        let clip = ClipGroup {
            name: "still".into(),
            period: 9.0,
            tracks: vec![track(0, &[[4.0, 0.0, 2.0], [5.0, 0.0, 2.0]])],
        };
        let file: Value = serde_json::from_str(&write_clip(&clip).unwrap().0).unwrap();
        assert_eq!(file["nodes"]["head"]["tx"], 2.0);
    }
}
