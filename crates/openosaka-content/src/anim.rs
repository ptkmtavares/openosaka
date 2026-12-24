//! Scalar animation tracks and clip groups decoded from GLB animation data.

use crate::model::{
    AccessorRequest, AccessorSpan, AccessorType, ChunkPolicy, ComponentType, check_accessor_type, parse_json, split_glb,
};
use crate::{ContentError, Result};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;

/// Name of the glTF extension containing scalar-track documents.
const EXTENSION: &str = "OPENOSAKA_scalar_tracks";
/// Plain transform target code in the scalar-track extension. Source: HGA control target type.
pub(crate) const NODE_TARGET: u32 = 4;
/// Skin joint target code in the scalar-track extension. Source: HGA control target type.
pub(crate) const SKIN_JOINT_TARGET: u32 = 11;

/// What a clip reads of its GLB's JSON; the preview animation and nodes beside it are skipped, not built.
#[derive(Deserialize)]
struct Document<'a> {
    #[serde(borrow)]
    accessors: Option<Vec<Accessor<'a>>>,
    #[serde(rename = "bufferViews")]
    buffer_views: Option<Vec<BufferView>>,
    #[serde(borrow)]
    extensions: Option<Extensions<'a>>,
}

#[derive(Deserialize)]
struct Accessor<'a> {
    #[serde(rename = "type")]
    kind: Option<&'a str>,
    #[serde(rename = "componentType")]
    component_type: Option<u32>,
    count: Option<usize>,
    #[serde(rename = "bufferView")]
    buffer_view: Option<usize>,
    #[serde(rename = "byteOffset", default, deserialize_with = "stated")]
    byte_offset: Option<usize>,
}

#[derive(Deserialize)]
struct BufferView {
    #[serde(rename = "byteOffset", default, deserialize_with = "stated")]
    byte_offset: Option<usize>,
    #[serde(rename = "byteLength")]
    byte_length: Option<usize>,
    #[serde(rename = "byteStride", default, deserialize_with = "stated")]
    byte_stride: Option<usize>,
}

/// A key that may be left out but, when written, must hold an integer: `null` is not the same as absent.
fn stated<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Option<usize>, D::Error> {
    usize::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
struct Extensions<'a> {
    #[serde(rename = "OPENOSAKA_scalar_tracks", borrow)]
    scalar_tracks: Option<Group<'a>>,
}

#[derive(Deserialize)]
struct Group<'a> {
    group: Option<String>,
    period: Option<f64>,
    /// Each track is read on its own, so that its errors can name it.
    #[serde(borrow)]
    tracks: Option<Vec<&'a RawValue>>,
}

#[derive(Deserialize)]
struct Track {
    target: Option<Target>,
    target_type: Option<u32>,
    component: Option<u32>,
    curve: Option<String>,
    mode: Option<u32>,
    segments: Option<usize>,
}

/// The single-key object naming what a track animates.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Target {
    Node(String),
    Texture(String),
    Material(String),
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
    let (json, bin) = split_glb(&label, bytes, ChunkPolicy::Strict)?;
    let document: Document<'_> = parse_json(&label, json)?;

    let ext = document
        .extensions
        .and_then(|extensions| extensions.scalar_tracks)
        .ok_or_else(|| ContentError::Contract(format!("{label}: missing extensions.{EXTENSION}")))?;

    let ext_group = ext.group.ok_or_else(|| ContentError::Format(format!("{label}: missing {EXTENSION}.group")))?;
    if ext_group != group {
        return Err(ContentError::Contract(format!("{label}: extension group {ext_group:?} != requested {group:?}")));
    }

    let period = ext.period.ok_or_else(|| ContentError::Format(format!("{label}: missing {EXTENSION}.period")))? as f32;
    if !period.is_finite() || period <= 0.0 {
        return Err(ContentError::Contract(format!("{label}: invalid period {period}")));
    }

    let raw_tracks = ext.tracks.ok_or_else(|| ContentError::Format(format!("{label}: missing {EXTENSION}.tracks")))?;
    if raw_tracks.is_empty() {
        return Err(ContentError::Contract(format!("{label}: empty tracks list")));
    }

    let mut tracks = Vec::with_capacity(raw_tracks.len());
    for (idx, raw) in raw_tracks.into_iter().enumerate() {
        let here = TrackLabel { clip: &label, index: idx };
        let missing = |what: &str| ContentError::Format(format!("{here}: missing {what}"));
        // The derived reader would also take an array, field by field.
        if !raw.get().starts_with('{') {
            return Err(ContentError::Format(format!("{here}: not an object")));
        }
        let track: Track =
            serde_json::from_str(raw.get()).map_err(|error| ContentError::Format(format!("{here}: {error}")))?;
        let (target_kind, target) = match track.target.ok_or_else(|| missing("target"))? {
            Target::Node(name) => (TargetKind::Node, name),
            Target::Texture(name) => (TargetKind::Texture, name),
            Target::Material(name) => (TargetKind::Material, name),
        };
        if target.is_empty() {
            return Err(ContentError::Format(format!("{here}: invalid target name")));
        }
        let target_type = track.target_type.ok_or_else(|| missing("target_type"))?;
        let component = track.component.ok_or_else(|| missing("component"))?;
        let curve_name = track.curve.filter(|name| !name.is_empty()).ok_or_else(|| missing("curve name"))?;
        let mode = track.mode.ok_or_else(|| missing("mode"))?;
        if mode != 0 {
            return Err(ContentError::Contract(format!("{here}: unsupported curve mode {mode}")));
        }
        let accessor = track.segments.ok_or_else(|| missing("segments accessor"))?;
        let segments =
            read_segments(document.accessors.as_deref(), document.buffer_views.as_deref(), bin, accessor, here)?;
        if segments.is_empty() {
            return Err(ContentError::Contract(format!("{here}: curve {curve_name} has no segments")));
        }

        tracks.push(ScalarTrack { target, target_kind, target_type, component, curve_name, segments });
    }

    Ok(ClipGroup { name: group.to_owned(), period, tracks })
}

/// Names a track in an error; formatted only when one is returned.
#[derive(Clone, Copy)]
struct TrackLabel<'a> {
    clip: &'a str,
    index: usize,
}

impl std::fmt::Display for TrackLabel<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} track {}", self.clip, self.index)
    }
}

/// The `(duration, delta, base)` triples of a float `VEC3` accessor.
fn read_segments(
    accessors: Option<&[Accessor<'_>]>,
    views: Option<&[BufferView]>,
    bin: &[u8],
    accessor_idx: usize,
    here: TrackLabel<'_>,
) -> Result<Vec<CurveSegment>> {
    let request = AccessorRequest::new(AccessorType::Vec3, ComponentType::Float);
    let fail = |what: std::fmt::Arguments<'_>| ContentError::Format(format!("{here}: {what}"));
    let acc = accessors
        .ok_or_else(|| fail(format_args!("missing accessors array")))?
        .get(accessor_idx)
        .ok_or_else(|| fail(format_args!("accessor {accessor_idx} out of bounds")))?;
    check_accessor_type(here, accessor_idx, acc.kind, acc.component_type, request)?;
    let count = acc.count.ok_or_else(|| fail(format_args!("accessor {accessor_idx} missing count")))?;
    let view_idx = acc.buffer_view.ok_or_else(|| fail(format_args!("accessor {accessor_idx} missing bufferView")))?;
    let view = views
        .ok_or_else(|| fail(format_args!("missing bufferViews array")))?
        .get(view_idx)
        .ok_or_else(|| fail(format_args!("bufferView {view_idx} out of bounds")))?;
    let span = AccessorSpan {
        count,
        view: view_idx,
        view_offset: view.byte_offset.unwrap_or(0),
        view_len: view.byte_length.ok_or_else(|| fail(format_args!("bufferView {view_idx} missing byteLength")))?,
        view_stride: view.byte_stride,
        offset: acc.byte_offset.unwrap_or(0),
    };
    let elements = span.elements(here, bin, accessor_idx, request)?;
    let mut segments = Vec::with_capacity(elements.len());
    for (index, bytes) in elements.iter().enumerate() {
        let duration = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let delta = f32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let base = f32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        if !duration.is_finite() || !delta.is_finite() || !base.is_finite() {
            return Err(ContentError::Format(format!("{here} segment {index}: non-finite segment scalar")));
        }
        segments.push(CurveSegment { duration, delta, base });
    }
    Ok(segments)
}
