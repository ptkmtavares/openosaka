//! Scalar animation tracks and clip groups decoded from GLB animation data.

use crate::model::{AccessorRequest, AccessorType, ComponentType, parse_glb_chunks, read_accessor_elements};
use crate::{ContentError, Result};

/// Name of the glTF extension containing scalar-track documents.
const EXTENSION: &str = "OPENOSAKA_scalar_tracks";
/// Plain transform target code in the scalar-track extension. Source: HGA control target type.
pub(crate) const NODE_TARGET: u32 = 4;
/// Skin joint target code in the scalar-track extension. Source: HGA control target type.
pub(crate) const SKIN_JOINT_TARGET: u32 = 11;

fn required_u32(label: &str, value: &serde_json::Value, key: &str) -> Result<u32> {
    value[key]
        .as_u64()
        .and_then(|number| u32::try_from(number).ok())
        .ok_or_else(|| ContentError::Format(format!("{label}: missing {key}")))
}

/// Node, texture, or material that a scalar track animates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// A scene node.
    Node,
    /// A texture.
    Texture,
    /// A material.
    Material,
}

/// One segment of a scalar curve, with its duration and value terms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurveSegment {
    /// Segment duration. Decoding retains finite source values; decoration clips require a positive duration.
    pub duration: f32,
    /// Value change over the segment.
    pub delta: f32,
    /// Value at the segment start.
    pub base: f32,
}

/// Animated scalar channel: one target property and the curve segments that drive it.
#[derive(Debug, Clone, PartialEq)]
pub struct ScalarTrack {
    /// Name of the node, texture, or material the track targets.
    pub target: String,
    /// Kind of the target.
    pub target_kind: TargetKind,
    /// Target type code from the source extension.
    pub target_type: u32,
    /// Component of the target type that the track drives.
    pub component: u32,
    /// Name of the source curve.
    pub curve_name: String,
    /// Curve segments, in time order.
    pub segments: Vec<CurveSegment>,
}

impl ScalarTrack {
    /// The track's duration in native frames, summed left to right as the controller reads it.
    pub fn frame_count(&self) -> f32 {
        self.segments.iter().fold(0.0f32, |start, segment| start + segment.duration)
    }
}

/// Named group of scalar tracks that play over one period.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipGroup {
    /// Clip group name.
    pub name: String,
    /// Period of the group.
    pub period: f32,
    /// Tracks in the group.
    pub tracks: Vec<ScalarTrack>,
}

impl ClipGroup {
    /// The common duration for an action clip, or `None` if its tracks disagree or cannot run.
    pub fn controller_period(&self) -> Option<f32> {
        let mut counts = self.tracks.iter().map(ScalarTrack::frame_count);
        let first = counts.next()?;
        (first.is_finite()
            && first >= 1.0
            && first < i32::MAX as f32
            && counts.all(|count| count.to_bits() == first.to_bits()))
        .then_some(first)
    }
}

/// Decodes one clip group from a GLB's `OPENOSAKA_scalar_tracks` extension.
pub fn decode_glb_anim(group: &str, bytes: &[u8]) -> Result<ClipGroup> {
    let label = format!("anim {group}");
    let (json, bin) = parse_glb_chunks(&label, bytes)?;

    let ext = json
        .get("extensions")
        .and_then(|e| e.get(EXTENSION))
        .ok_or_else(|| ContentError::Contract(format!("{label}: missing extensions.{EXTENSION}")))?;

    let ext_group =
        ext["group"].as_str().ok_or_else(|| ContentError::Format(format!("{label}: missing {EXTENSION}.group")))?;
    if ext_group != group {
        return Err(ContentError::Contract(format!("{label}: extension group {ext_group:?} != requested {group:?}")));
    }

    let period = ext["period"]
        .as_f64()
        .ok_or_else(|| ContentError::Format(format!("{label}: missing {EXTENSION}.period")))? as f32;
    if !period.is_finite() || period <= 0.0 {
        return Err(ContentError::Contract(format!("{label}: invalid period {period}")));
    }

    let raw_tracks =
        ext["tracks"].as_array().ok_or_else(|| ContentError::Format(format!("{label}: missing {EXTENSION}.tracks")))?;
    if raw_tracks.is_empty() {
        return Err(ContentError::Contract(format!("{label}: empty tracks list")));
    }

    let mut tracks = Vec::with_capacity(raw_tracks.len());
    for (idx, tr) in raw_tracks.iter().enumerate() {
        let here = format!("{label} track {idx}");
        let Some((kind_str, target_val)) =
            tr["target"].as_object().filter(|o| o.len() == 1).and_then(|o| o.iter().next())
        else {
            return Err(ContentError::Format(format!("{here}: target must be a single-key object")));
        };
        let target_kind = match kind_str.as_str() {
            "node" => TargetKind::Node,
            "texture" => TargetKind::Texture,
            "material" => TargetKind::Material,
            other => {
                return Err(ContentError::Contract(format!("{here}: unsupported target kind {other:?}")));
            }
        };
        let target = target_val
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ContentError::Format(format!("{here}: invalid target name")))?
            .to_owned();

        let target_type = required_u32(&here, tr, "target_type")?;
        let component = required_u32(&here, tr, "component")?;
        let curve_name = tr["curve"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ContentError::Format(format!("{here}: missing curve name")))?
            .to_owned();
        let mode = required_u32(&here, tr, "mode")?;
        if mode != 0 {
            return Err(ContentError::Contract(format!("{here}: unsupported curve mode {mode}")));
        }

        let seg_acc = tr["segments"]
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .ok_or_else(|| ContentError::Format(format!("{here}: missing segments accessor")))?;
        let seg_elems = read_accessor_elements(
            &here,
            &json,
            bin,
            seg_acc,
            AccessorRequest::new(AccessorType::Vec3, ComponentType::Float),
        )?;
        if seg_elems.is_empty() {
            return Err(ContentError::Contract(format!("{here}: curve {curve_name} has no segments")));
        }
        let mut segments = Vec::with_capacity(seg_elems.len());
        for (s_idx, bytes) in seg_elems.iter().enumerate() {
            let duration = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            let delta = f32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
            let base = f32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
            if !duration.is_finite() || !delta.is_finite() || !base.is_finite() {
                return Err(ContentError::Format(format!("{here} segment {s_idx}: non-finite segment scalar")));
            }
            segments.push(CurveSegment { duration, delta, base });
        }

        tracks.push(ScalarTrack { target, target_kind, target_type, component, curve_name, segments });
    }

    Ok(ClipGroup { name: group.to_owned(), period, tracks })
}
