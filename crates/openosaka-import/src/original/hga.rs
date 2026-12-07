//! Source HGA records, without pose evaluation or scene-node policy.
//! Byte layout checked against the original's animation catalog.

use std::collections::HashSet;

use super::{ErrorKind, FormatError, Reader};

/// Parsed HGA animation member: curves, controls and groups borrowed from the source bytes.
/// Each table retains source order; offsets retain the cross-table ordering.
#[derive(Debug)]
pub struct Hga<'a> {
    /// Curve records.
    pub curves: Vec<HgaCurve<'a>>,
    /// Control records that bind curves to scene targets.
    pub controls: Vec<HgaControl<'a>>,
    /// Named groups of controls.
    pub groups: Vec<HgaGroup<'a>>,
    consumed: usize,
}

impl Hga<'_> {
    /// Number of input bytes consumed by parsing.
    pub fn consumed_bytes(&self) -> usize {
        self.consumed
    }
}

#[derive(Debug)]
/// Named animation curve and its segments.
pub struct HgaCurve<'a> {
    /// Record-header offset relative to the supplied HGA member.
    pub offset: usize,
    /// Curve name, borrowed from the member.
    pub name: &'a str,
    /// Source mode word; only mode zero is parsed.
    pub mode: u32,
    /// Segments in source order.
    pub segments: Vec<HgaSegment>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
/// One curve segment with its stored parameters.
pub struct HgaSegment {
    /// Offset of the first source scalar relative to the supplied member.
    pub offset: usize,
    /// Segment duration as stored in the source.
    pub duration: f32,
    /// Value change over the segment, as stored.
    pub delta: f32,
    /// Starting value of the segment, as stored.
    pub base: f32,
}

#[derive(Debug)]
/// Binds one curve to a scene target component.
pub struct HgaControl<'a> {
    /// Record-header offset relative to the supplied member.
    pub offset: usize,
    /// Control name, borrowed from the member.
    pub name: &'a str,
    /// Name of the curve this control plays.
    pub curve: &'a str,
    /// Name of the scene target node.
    pub target: &'a str,
    /// Target kind code as stored; resolved by the scene loader.
    pub target_type: u32,
    /// Component of the target driven by the curve, as stored.
    pub component: u32,
}

#[derive(Debug)]
/// Named group of controls.
pub struct HgaGroup<'a> {
    /// Record-header offset relative to the supplied member.
    pub offset: usize,
    /// Group name, borrowed from the member.
    pub name: &'a str,
    /// Names of the member controls, in order.
    pub control_names: Vec<&'a str>,
}

/// Parse complete mode-zero curves, controls and groups, borrowing all names.
/// Named HGA references must resolve; target nodes are resolved when the scene binds a clip.
pub fn parse_hga(bytes: &[u8]) -> Result<Hga<'_>, FormatError> {
    let mut source = Reader::new(bytes, 0, None);
    let mut parsed = Hga { curves: Vec::new(), controls: Vec::new(), groups: Vec::new(), consumed: bytes.len() };
    let mut curve_names = HashSet::new();
    let mut control_names = HashSet::new();
    read_records(&mut source, &mut parsed, &mut curve_names, &mut control_names)?;
    validate_references(&parsed, &curve_names, &control_names)?;
    Ok(parsed)
}

fn read_records<'a>(
    source: &mut Reader<'a>,
    parsed: &mut Hga<'a>,
    curve_names: &mut HashSet<&'a str>,
    control_names: &mut HashSet<&'a str>,
) -> Result<(), FormatError> {
    let mut group_names = HashSet::new();
    while source.remaining() != 0 {
        let offset = source.position();
        source.tag = None;
        let tag = source.u32("record tag")?;
        source.tag = Some(tag);
        let total = source.u32("record length")? as usize;
        if total < 8 {
            return Err(source.error(ErrorKind::InvalidLength, "record length"));
        }
        let payload = source.take(total - 8, "record payload")?;
        let mut reader = Reader::new(payload, offset + 8, Some(tag));
        if !matches!(tag, 7..=9) {
            return Err(reader.error(ErrorKind::Unsupported, "HGA record tag"));
        }
        let name = reader.string("name")?;
        match tag {
            8 => {
                let mode = reader.u32("curve mode")?;
                if mode != 0 {
                    return Err(reader.error(ErrorKind::Unsupported, "curve mode"));
                }
                let count = reader.count(12, "segment count")?;
                let length =
                    count.checked_mul(12).ok_or_else(|| reader.error(ErrorKind::InvalidLength, "segment count"))?;
                let base = reader.base + reader.position();
                let segment_bytes = reader.take(length, "segments")?;
                reader.finish()?;
                // Validate all scalar words before allocating the decoded segment table.
                let mut scalars = Reader::new(segment_bytes, base, Some(tag));
                while scalars.remaining() != 0 {
                    let scalar_offset = scalars.base + scalars.position();
                    if !scalars.f32("segment scalar")?.is_finite() {
                        return Err(FormatError {
                            offset: scalar_offset,
                            tag: Some(tag),
                            kind: ErrorKind::InvalidPayload,
                            field: "nonfinite segment scalar",
                        });
                    }
                }
                if !curve_names.insert(name) {
                    return Err(reference_error(offset, tag, "duplicate curve name"));
                }
                let mut segments = Vec::new();
                segments
                    .try_reserve_exact(count)
                    .map_err(|_| reader.error(ErrorKind::InvalidLength, "segment allocation"))?;
                let mut scalars = Reader::new(segment_bytes, base, Some(tag));
                for _ in 0..count {
                    let offset = scalars.base + scalars.position();
                    let [duration, delta, base] = scalars.floats::<3>("segment scalars")?;
                    segments.push(HgaSegment { offset, duration, delta, base });
                }
                parsed.curves.push(HgaCurve { offset, name, mode, segments });
            }
            7 => {
                let curve = reader.string("curve name")?;
                let target = reader.string("target name")?;
                let target_type = reader.u32("target type")?;
                let component = reader.u32("component")?;
                reader.finish()?;
                if !control_names.insert(name) {
                    return Err(reference_error(offset, tag, "duplicate control name"));
                }
                parsed.controls.push(HgaControl { offset, name, curve, target, target_type, component });
            }
            9 => {
                let count = reader.count(4, "control count")?;
                let names_reader = reader;
                // Minimum-size count bounds alone do not prove every string terminates.
                for _ in 0..count {
                    reader.string("control name")?;
                }
                reader.finish()?;
                if !group_names.insert(name) {
                    return Err(reference_error(offset, tag, "duplicate group name"));
                }
                let mut names = Vec::new();
                names
                    .try_reserve_exact(count)
                    .map_err(|_| reader.error(ErrorKind::InvalidLength, "control-name allocation"))?;
                reader = names_reader;
                for _ in 0..count {
                    names.push(reader.string("control name")?);
                }
                parsed.groups.push(HgaGroup { offset, name, control_names: names });
            }
            _ => unreachable!("supported tags checked above"),
        }
    }
    Ok(())
}

fn validate_references(
    parsed: &Hga<'_>,
    curve_names: &HashSet<&str>,
    control_names: &HashSet<&str>,
) -> Result<(), FormatError> {
    for control in &parsed.controls {
        if !curve_names.contains(control.curve) {
            return Err(reference_error(control.offset, 7, "missing named curve"));
        }
    }
    for group in &parsed.groups {
        for name in &group.control_names {
            if !control_names.contains(name) {
                return Err(reference_error(group.offset, 9, "missing named control"));
            }
        }
    }
    Ok(())
}

fn reference_error(offset: usize, tag: u32, field: &'static str) -> FormatError {
    FormatError { offset, tag: Some(tag), kind: ErrorKind::InvalidReference, field }
}
