//! The gates of the groups and the accepted exceptions: which failing rows fail the audit, and why a row is excused.

use super::looks::{FLAWS, flawed};
use super::{Gate, Group, Scored, Shape, Verdict};

/// A transition whose gameplay instance steps more than this many units in one frame relocates the body of room size (a door,
/// the bed, a chair). Larger than every walk arrival's and handoff's instance step and smaller than every such relocation.
const RELOCATION_MIN: f32 = 100.0;

/// A transition whose koshi pops more than this many units with the instance in place leaves the room: the teleporter clip
/// goes through the sky and `doorIn00` brings her back, a pop of thousands of units. Larger than any pose pop inside the room.
const OFF_STAGE_MIN: f32 = 1000.0;

/// Real-teleport rows: Osaka leaving through the door, coming back in, or using the teleporter item
/// (`openosaka_sim::Tables::teleports`: the transition's from or to action is one of them). When such a transition relocates
/// the body (the instance steps more than [`RELOCATION_MIN`], or koshi pops out of the room, [`OFF_STAGE_MIN`]) the layer cuts every
/// bone, prop and the instance where koshi's world position jumps (`transition::TELEPORT_JUMP_MIN`), so the presented pose is the
/// authoritative one at that update and its pops are the source's own; the door's handoff of the instance to koshi moves no
/// such jump and blends. Such a row is excused when the presentation is at most [`TELEPORT_MAX_VS_AUTH`] times the source pop
/// (the transition's authoritative ratio, floored at 1: ordinary motion counts as a pop of 1; `inst_step` is the largest instance
/// step of the window, which near [`RELOCATION_MIN`] may differ from the layer's per-update test by a walking step): before the
/// cut the presentation may lag the source (a blend in flight, the carried swing of a walk) and the cut lands that lag with the
/// pop. Relocations that are not real teleports (the bed, a chair, the kotatsu) are judged like any other row. Reported
/// with its numbers, never hidden.
const TELEPORT_MAX_VS_AUTH: f32 = 3.0;
pub(super) const TELEPORT_REASON: &str = "real teleport (door or teleporter): the body jumps and is cut, or hands over to the instance (presented within 3x of the source)";

/// A failing row whose presented ratio exceeds this share of the authoritative source pop is a `defect` (the layer adds to
/// the pop).
pub(super) const DEFECT_SHARE: f32 = 1.25;
/// A failing row whose presented ratio is at least this share of the source pop is a `flip` (the layer passes the pop
/// through); between the two shares of [`DEFECT_SHARE`] and this one the layer reduced it only a little.
pub(super) const FLIP_SHARE: f32 = 0.9;

impl Scored {
    pub(super) fn failing(&self) -> bool {
        matches!(self.verdict, Verdict::Uncured | Verdict::Introduced)
    }
    /// The shape of a failing row.
    pub(super) fn shape(&self) -> Option<Shape> {
        self.failing().then(|| {
            if self.verdict == Verdict::Introduced || self.ratio > DEFECT_SHARE * self.class_auth_ratio {
                Shape::Defect
            } else if self.ratio >= FLIP_SHARE * self.class_auth_ratio {
                Shape::Flip
            } else {
                Shape::Limit
            }
        })
    }
    /// Why the row is an accepted exception ([`TELEPORT_REASON`]), if it is.
    pub(super) fn accepted(&self) -> Option<&'static str> {
        self.shape()?;
        let relocated = self.body_step > RELOCATION_MIN || self.tr_peak > OFF_STAGE_MIN;
        (self.teleports && relocated && self.ratio <= TELEPORT_MAX_VS_AUTH * self.class_auth_ratio.max(1.0))
            .then_some(TELEPORT_REASON)
    }
}

impl Group {
    pub(super) fn failing(&self) -> usize {
        self.rows.iter().filter(|r| r.failing()).count()
    }
    pub(super) fn count(&self, verdict: Verdict) -> usize {
        self.rows.iter().filter(|r| r.verdict == verdict).count()
    }
    /// The rows that fail the audit under the group's gate.
    pub(super) fn gated(&self) -> Vec<&Scored> {
        self.rows
            .iter()
            .filter(|row| match self.gate {
                Gate::Strict => row.failing() && row.accepted().is_none(),
                Gate::DefectsOnly => row.shape() == Some(Shape::Defect) && row.accepted().is_none(),
            })
            .collect()
    }
    /// The transitions that look wrong, each with its first flaw; a body put somewhere else is not looked at.
    pub(super) fn flawed(&self) -> Vec<(&Scored, usize)> {
        let looked = self.rows.iter().filter(|row| !row.teleport).filter_map(|row| Some((row, row.looks?)));
        looked.filter_map(|(row, looks)| Some((row, (0..FLAWS.len()).find(|&flaw| flawed(&looks, flaw))?))).collect()
    }
    /// Failing rows by `[flip, limit, defect, teleport]` (see the report text).
    pub(super) fn classes(&self) -> [usize; 4] {
        let mut out = [0; 4];
        for (row, shape) in self.rows.iter().filter_map(|row| row.shape().map(|shape| (row, shape))) {
            out[match shape {
                Shape::Defect => 2,
                Shape::Flip => 0,
                Shape::Limit => 1,
            }] += 1;
            out[3] += usize::from(row.teleport);
        }
        out
    }
}
