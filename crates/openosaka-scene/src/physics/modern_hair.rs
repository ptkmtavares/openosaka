//! The modern hair (setting `secondary_physics`): the nine free guides of the hair on the
//! shared solver ([`Solver`]) and the collider world.
//!
//! Seven guides are roots the head carries; the nine free guides hang from them. The original solver resets the roots
//! at every substep and damps every guide to 40% of its speed, so a strand follows the head rigidly and never swings.
//! Here the roots travel from their last position to the new one across the substeps of an update, so a moving head
//! drags the strands. Every free guide is a damped oscillator around its rest position, the place the head carries it
//! to (the front locks: their position at construction; the back strands: straight down from their roots by the rod length;
//! both kept in the frame of the head, unless the model lets a strand hang, [`Hang`]): natural frequency [`NATURAL_FREQUENCY`], damping ratio
//! [`DAMPING_RATIO`]. The drag over the stiffness sets how far a strand trails the head while it walks, the damping ratio
//! how it swings back when the head stops (one overshoot of a few percent). A strand is a chain of links at the source rest lengths, the two strands of two segments also
//! resist bending ([`BEND_STIFFNESS`]). After every substep the guides and the middle of every segment are held out of the
//! shoulders, arms, torso and room by [`Garment::project_with`]. The front locks keep the thickness of the strip
//! facing the body; room contacts keep the conservative half-width used for the candidate search.
//! The head surface is swept from one drawn pose to the next, before the last room projection.
//!
//! The wind of the electric fan ([`Wind`]: a cone that opens from its blade and thins out with the distance) moves the
//! rest position of every free guide that stands in the stream, so the same oscillator holds those strands off the head
//! along the air; gusts of it, out of step from strand to strand, make them sway.
//!
//! A strand whose root jumps farther than the world's carry distance (a share of the actor's reference length) in one update (a relocation, a pose cut) is carried along
//! with it instead of being whipped across the room.
//!
//! Hair at rest sleeps: while the head, the body and the air stand still and no guide moves, an update changes nothing and is
//! skipped ([`ModernHair::sleeps`]).
use std::cell::OnceCell;

use crate::error::contract;
use openosaka_content::{contract::HAIR_NAMES, physics::Meets};
use openosaka_core::math::{self, Mat4, Vec3};

use super::{
    body_skin::{bind_position, bind_scale, for_each_weighted},
    colliders::{BASE_HAIR_REFERENCE, ColliderWorld, Contact, Garment, Lengths, Penetration, Points},
    hair::guide_turn,
    hair_face::{FaceFrame, HairFace, transpose_direction},
};
use crate::{
    SceneError,
    animation::{
        PoseNodeId, PoseState,
        blend::{AffineEnds, mix_affine_with},
    },
    physics::solver::{Link, Motion, Solver},
    physics::wind::Wind,
    physics::{HAIR_ANCHORS, HAIR_BACK_FIRST, HAIR_BENDS, HAIR_TOPOLOGY, Hair},
    scene::{SceneAssets, shader_rows},
};

/// Hair guides (`HAIR_NAMES`).
const GUIDES: usize = 16;
/// Guide pairs (a drawn segment each).
const SEGMENTS: usize = 9;
/// Guides the head carries.
const ROOTS: usize = HAIR_ANCHORS.len();
/// Points the colliders work on: every guide, then the middle of every segment.
const PROBES: usize = GUIDES + SEGMENTS;
/// Integration substeps of one update.
pub(super) const SUBSTEPS: u32 = 4;
/// Relaxation passes over the links per substep.
pub(super) const PASSES: u32 = 2;
/// Collision rounds over the guides and the middles of the segments per substep.
pub(super) const MIDDLE_ROUNDS: usize = 2;
/// Natural frequency of a free guide around its rest position, radians per update. A guide whose rest moves at `v` units
/// per update lags it by `2 DAMPING_RATIO v / NATURAL_FREQUENCY` (drag over stiffness).
pub(crate) const NATURAL_FREQUENCY: f32 = 0.11;
/// Damping ratio of a free guide: 0.8 swings past its rest by 1.5% once and is within a tenth of the trail after about
/// `2.3 / (0.8 NATURAL_FREQUENCY)` updates; 1 does not overshoot, 0.5 swings 16%.
pub(crate) const DAMPING_RATIO: f32 = 0.8;
/// Share of the bend one pass removes between the ends of a strand of two segments.
pub(super) const BEND_STIFFNESS: f32 = 0.2;
/// How far the full wind of the fan holds a free guide off its rest, in reference lengths of the hair: the rods then
/// swing a strand a long way out to the side. A modern-only presentation value: the original has no wind.
pub(super) const WIND_PUSH: f32 = 2.0;
/// Distance from the blade, in reference lengths of the actor, at which the stream of the fan has faded out (a small fan
/// is felt about two metres away). A modern-only presentation value: the original has no wind.
pub(super) const WIND_REACH: f32 = 1.5;
/// Radians per update of the gusts that make the strands sway in the wind: below the natural frequency of a guide
/// ([`NATURAL_FREQUENCY`]), where the oscillator (damping ratio [`DAMPING_RATIO`], no resonance) follows a gust with about
/// 0.8 of its amplitude; the period is about 1.3 s. A modern-only presentation value.
const GUST_FREQUENCY: f32 = 0.08;
/// Share of the push a gust adds and takes away (below 1, so the wind never blows backwards): the strands sway as far as
/// the wind is strong. A modern-only presentation value.
const GUST_SHARE: f32 = 0.7;
/// Radians between the gusts of two neighbouring guides: the nine free guides then differ by at least 0.3 radians (a
/// spread of 2 pi / 7 would put guides 7 apart in step). A modern-only presentation value.
const GUST_SPREAD: f32 = 1.1;

/// How far a guide's rest position may drift from where the last computed update had it while the hair sleeps (units, a small
/// part of a pixel at the default camera): the strands stay behind by at most this much and take it up when they wake.
/// Source: modern tuning.
pub(super) const SLEEP_DRIFT: f32 = 0.05;
/// Largest motion in one update that counts as standing still, of a body shape or a guide (units). Source: modern tuning.
pub(super) const SLEEP_MOTION: f32 = 0.01;
/// Updates at rest before the hair sleeps: a strand that turns back at the end of a swing stands still for one. Source:
/// modern tuning.
pub(super) const SLEEP_AFTER: u32 = 3;

/// How a loose point of the hair moves in one substep: the oscillator of [`NATURAL_FREQUENCY`] and [`DAMPING_RATIO`].
pub(super) fn hair_motion() -> Motion {
    let frequency = NATURAL_FREQUENCY / SUBSTEPS as f32;
    Motion { retain: (-2.0 * DAMPING_RATIO * frequency).exp(), gravity: [0.0; 3], spring: frequency * frequency }
}

/// The phase of the gusts one update after `gust`.
pub(super) fn next_gust(gust: f32) -> f32 {
    (gust + GUST_FREQUENCY) % core::f32::consts::TAU
}

/// Where `winds`, together no stronger than one full stream of `push` units, hold a point off its `rest`. `gust` is the
/// phase of the gusts, which the point `index` feels out of step with its neighbours.
pub(super) fn blown(rest: Vec3, winds: &[Wind], reach: f32, push: f32, gust: f32, index: usize) -> Vec3 {
    let gust = 1.0 + GUST_SHARE * (gust + index as f32 * GUST_SPREAD).sin();
    let air =
        winds.iter().filter(|wind| !wind.is_calm()).fold([0.0; 3], |air, wind| math::add(air, wind.at(rest, reach)));
    let air = math::scale(air, math::length(air).max(1.0).recip());
    math::add(rest, math::scale(air, push * gust))
}

/// `offset` turned by `share` of the shortest turn that brings `up` back to the vertical: the whole share undoes the
/// tilt of a carrier whose upward direction is `up` (unit length) and leaves the way it faces alone.
pub(super) fn untilt(up: Vec3, share: f32, offset: Vec3) -> Vec3 {
    let axis = math::cross(up, [0.0, 1.0, 0.0]);
    let sine = math::length(axis);
    if sine <= f32::EPSILON {
        return offset;
    }
    let axis = math::scale(axis, sine.recip());
    let (sin, cos) = (share * sine.atan2(up[1])).sin_cos();
    let across = math::add(math::scale(offset, cos), math::scale(math::cross(axis, offset), sin));
    math::add(across, math::scale(axis, math::dot(axis, offset) * (1.0 - cos)))
}

/// The strands that hang: per root (`HAIR_ANCHORS` order) the share of the head's tilt its strand does not follow, and the
/// direction that is up in the rest pose of the model, in the frame of the head.
#[derive(Clone, Copy)]
pub(crate) struct Hang {
    pub(crate) shares: [f32; ROOTS],
    pub(crate) up: Vec3,
}

fn midpoint(a: Vec3, b: Vec3) -> Vec3 {
    math::scale(math::add(a, b), 0.5)
}

/// Persistent state of the modern hair; the guides themselves live in [`Hair`].
pub(crate) struct ModernHair {
    solver: Solver,
    /// Per guide: the root slot (index into `HAIR_ANCHORS`) of its strand.
    root_of: [usize; GUIDES],
    /// Per guide: moved by the solver (every guide but the roots).
    loose: [bool; GUIDES],
    previous_anchors: Option<[Vec3; ROOTS]>,
    previous_head: Option<Mat4>,
    /// Updates running that everything the hair depends on was at rest.
    quiet: u32,
    /// The farthest a guide moved in the last computed update (units).
    moved: f32,
    /// Whether the last update had a collider world: hair that was not drawn has met none.
    met: bool,
    /// Phase of the gusts, radians.
    gust: f32,
    face: Option<HairFace>,
    /// Where the head carries each guide, in the frame of the head.
    rest_in_head: [Vec3; GUIDES],
    /// `None` when every strand follows the head.
    hang: Option<Hang>,
    /// Where the guides rest in the world of this update, the wind included.
    rest: [Vec3; GUIDES],
    probes: [Vec3; PROBES],
    probes_before: [Vec3; PROBES],
    probe_loose: [bool; PROBES],
    probe_radius: [f32; PROBES],
    /// Head-local offsets from the front segments to the strip vertices they carry.
    front_offsets: [Vec<Vec3>; HAIR_BACK_FIRST],
    front_rest: [Vec3; HAIR_BACK_FIRST],
    /// Mean rest length of a strand's segments (world units): the reference length of the hair.
    reference: f32,
    /// Distance from the blade at which the wind has faded out (world units).
    wind_reach: f32,
    /// Root travel in one update above which its strand is carried along rather than dragged (world units).
    carry: f32,
    /// The hair's side of the collider world: its candidates and contact settings.
    garment: Garment,
}

impl ModernHair {
    /// `rest_in_head`: where the head carries every guide, in the frame of the head. `clearance` describes the
    /// strand cross-sections, in `HAIR_TOPOLOGY` order. `actor_reference` scales the relocation distance.
    pub(crate) fn new(
        hair: &Hair,
        rest_in_head: [Vec3; GUIDES],
        clearance: StrandClearance,
        face: Option<HairFace>,
        actor_reference: f32,
    ) -> Self {
        let lengths = hair.rest_lengths();
        let sum: f32 = lengths.iter().sum();
        let reference = if sum.is_finite() && sum > 0.0 { sum / SEGMENTS as f32 } else { BASE_HAIR_REFERENCE };
        let mut links: Vec<Link> = (0..SEGMENTS)
            .map(|index| {
                let (a, b) = HAIR_TOPOLOGY[index];
                Link { a, b, rest: lengths[index], stiffness: 1.0 }
            })
            .collect();
        for (&(a, c), rest) in HAIR_BENDS.iter().zip(hair.rest_chords()) {
            links.push(Link { a, b: c, rest, stiffness: BEND_STIFFNESS });
        }
        let mut root_of = [usize::MAX; GUIDES];
        for (slot, &guide) in HAIR_ANCHORS.iter().enumerate() {
            root_of[guide] = slot;
        }
        for &(a, b) in &HAIR_TOPOLOGY {
            root_of[b] = root_of[a];
        }
        let loose: [bool; GUIDES] = core::array::from_fn(|guide| !HAIR_ANCHORS.contains(&guide));
        let mut probe_loose = [true; PROBES];
        probe_loose[..GUIDES].copy_from_slice(&loose);
        let mut probe_radius = [0.0; PROBES];
        for (index, &(_, b)) in HAIR_TOPOLOGY.iter().enumerate() {
            probe_radius[b] = clearance.radii[index];
            probe_radius[GUIDES + index] = clearance.radii[index];
        }
        Self {
            solver: Solver::new(&links, &loose, hair_motion(), PASSES, 1.0),
            root_of,
            loose,
            previous_head: None,
            quiet: 0,
            moved: f32::INFINITY,
            met: false,
            gust: 0.0,
            face,
            previous_anchors: None,
            rest_in_head,
            hang: None,
            rest: [[0.0; 3]; GUIDES],
            probes: [[0.0; 3]; PROBES],
            probes_before: [[0.0; 3]; PROBES],
            probe_loose,
            probe_radius,
            front_offsets: clearance.front_offsets,
            front_rest: core::array::from_fn(|i| hair.segment_rest(HAIR_TOPOLOGY[i].1)),
            reference,
            wind_reach: WIND_REACH * actor_reference,
            carry: Lengths::of(actor_reference).carry,
            garment: Garment::new(),
        }
    }

    /// The same hair with the strands `hang` names hanging by their share; a share of zero changes nothing.
    pub(crate) fn hanging(mut self, hang: Hang) -> Self {
        self.hang = hang.shares.iter().any(|&share| share > 0.0).then_some(hang);
        self
    }

    /// Where the guides rest under the head at `head_world`, without wind.
    fn carried(&self, head_world: &Mat4) -> [Vec3; GUIDES] {
        let mut rest = self.rest_in_head.map(|kept| math::transform_position(kept, head_world));
        let Some(Hang { shares, up }) = self.hang else { return rest };
        let (followed, up) = (rest, math::normalize(math::transform_normal(up, head_world), f32::EPSILON));
        for (a, b) in HAIR_TOPOLOGY {
            let share = shares[self.root_of[b]];
            if share > 0.0 {
                rest[b] = math::add(rest[a], untilt(up, share, math::sub(followed[b], followed[a])));
            }
        }
        rest
    }

    /// The surface of the head, if the model has one: the strands the model adds meet the same one.
    pub(crate) const fn face(&self) -> Option<&HairFace> {
        self.face.as_ref()
    }

    /// The reference length of the hair (world units): the mean rest length of its nine strand segments.
    #[cfg(test)]
    pub(crate) fn reference_length(&self) -> f32 {
        self.reference
    }

    /// One update: the roots move to `anchors`, the free guides integrate and, after each substep, `world` (the body
    /// is drawn) holds them and the segment middles out of the shoulders, arms, torso and the room. `winds` is the air
    /// that moves the free guides in its streams off their rest; together they are no stronger than one full stream.
    /// Hair at rest is left as it is. Returns how many strands were carried along with a relocating root.
    pub(crate) fn step(
        &mut self,
        hair: &mut Hair,
        anchors: [Vec3; ROOTS],
        head_world: &Mat4,
        winds: &[Wind],
        mut world: Option<&mut ColliderWorld>,
    ) -> usize {
        self.gust = next_gust(self.gust);
        let calm = winds.iter().all(Wind::is_calm);
        if self.sleeps(head_world, calm, world.as_deref()) {
            return 0;
        }
        let (points, previous) = hair.state_mut();
        let start = *points;
        let push = WIND_PUSH * self.reference;
        self.rest = self.carried(head_world);
        if !calm {
            for guide in (0..GUIDES).filter(|&guide| self.loose[guide]) {
                self.rest[guide] = blown(self.rest[guide], winds, self.wind_reach, push, self.gust, guide);
            }
        }
        // The first update seeds the free guides where the head carries them, at rest: not in the pose the hair was built in
        // (the back strands would fall from it to hang for the first ~25 updates).
        if self.previous_anchors.is_none() {
            for guide in (0..GUIDES).filter(|&guide| self.loose[guide]) {
                (points[guide], previous[guide]) = (self.rest[guide], self.rest[guide]);
            }
        }
        let mut from = self.previous_anchors.unwrap_or(anchors);
        let mut carried_roots = 0_u8;
        for slot in 0..ROOTS {
            let shift = math::sub(anchors[slot], from[slot]);
            if shift[0] * shift[0] + shift[1] * shift[1] + shift[2] * shift[2] > self.carry * self.carry {
                carried_roots |= 1 << slot;
                for guide in (0..GUIDES).filter(|&guide| self.root_of[guide] == slot && self.loose[guide]) {
                    points[guide] = math::add(points[guide], shift);
                    previous[guide] = math::add(previous[guide], shift);
                }
                from[slot] = anchors[slot];
            }
        }
        let carried = carried_roots.count_ones() as usize;
        let contact = Contact::hair(self.reference);
        let from_head = if carried == 0 { self.previous_head.unwrap_or(*head_world) } else { *head_world };
        let contact_skin = Lengths::of(world.as_ref().map_or(0.0, |world| world.reference_length())).skin;
        let from_rows = head_rows(&from_head);
        let head_rows = head_rows(head_world);
        let ends = OnceCell::new();
        let mut swept_from = None;
        let mut rooted = [false; GUIDES];
        // The candidates of the whole update are found once, from where the guides and the segment middles stand when it starts:
        // every window of the search is dilated by the travel of one update, so the projections of the substeps test the same
        // pairs, and those of the guides alone are the front of the list the guides and middles found (see
        // `Garment::project`). A strand that travels farther than that in one update is caught by the next update's pairs:
        // the carry distance of a root (6 units on the base actor) is above the dilation (`Lengths::travel`, 4), so a strand
        // dragged 4 to 6 units in one update can meet a shape one update late.
        if let Some(world) = world.as_deref_mut() {
            fill(&mut self.probes, points, &HAIR_TOPOLOGY);
            // The mesh pass runs against the drawn head. Sweep from the last drawn guides, except across a relocation.
            if self.face.is_some()
                && carried < ROOTS
                && let Some(inverse) = self.previous_head.as_ref().and_then(|head| math::inverse(head).ok())
            {
                swept_from = Some(core::array::from_fn::<_, PROBES, _>(|i| {
                    let guide = if i < GUIDES { i } else { HAIR_TOPOLOGY[i - GUIDES].0 };
                    (self.probe_loose[i] && (carried_roots & (1 << self.root_of[guide])) == 0)
                        .then(|| math::transform_position(self.probes[i], &inverse))
                }));
            }
            self.garment.begin(world, contact, None, &self.probes, &self.probe_radius, &self.probe_loose, &[]);
            self.garment
                .release_rooted(world, |probe| (anchors[self.root_of[probe_guide(probe)]], self.probe_radius[probe]));
            rooted = core::array::from_fn(|guide| self.garment.is_released(guide));
        }
        for substep in 1..=SUBSTEPS {
            let alpha = substep as f32 / SUBSTEPS as f32;
            let (probes, probes_before, probe_radius) = (&mut self.probes, &mut self.probes_before, &self.probe_radius);
            let garment = &mut self.garment;
            let pose = OnceCell::new();
            let contact_pose = || {
                pose.get_or_init(|| {
                    let head = if substep == SUBSTEPS {
                        *head_world
                    } else {
                        let ends = ends.get_or_init(|| {
                            if (0..3).all(|i| from_rows[i][..3] == head_rows[i][..3]) {
                                AffineEnds::Linear
                            } else {
                                AffineEnds::new(&from_rows, &head_rows)
                            }
                        });
                        let rows = mix_affine_with(ends, &from_rows, &head_rows, alpha);
                        core::array::from_fn(|i| if i % 4 == 3 { head_world[i] } else { rows[i % 4][i / 4] })
                    };
                    HeadContact::new(head)
                })
                .as_ref()
            };
            let face_frame = if substep == SUBSTEPS {
                self.face.as_ref().and_then(|face| Some((face, contact_pose()?.face_frame())))
            } else {
                None
            };
            let loose = &self.probe_loose;
            let (offsets, rest) = (&self.front_offsets, &self.front_rest);
            self.solver.substep(
                points,
                previous,
                &self.rest,
                |points, previous| {
                    for (slot, &guide) in HAIR_ANCHORS.iter().enumerate() {
                        previous[guide] = points[guide];
                        points[guide] = math::lerp(from[slot], anchors[slot], alpha);
                    }
                },
                |points, previous| {
                    let Some(world) = world.as_deref_mut() else { return };
                    let mut face_hits = face_frame.as_ref().map(|_| [FaceHit::default(); PROBES]);
                    let mut project =
                        |world: &mut ColliderWorld, positions: &mut [Vec3], previous: &mut [Vec3], radii: &[f32]| {
                            let front = FrontContact::new(positions, offsets, rest, contact_pose);
                            let body_clearance = |i, radius, normal| front.clearance(i, radius, normal);
                            let hits = face_hits.as_mut();
                            let swept_from = swept_from.as_ref();
                            let face_contact = face_frame.as_ref().zip(hits).map(|((face, frame), hits)| {
                                move |i: usize, radius: f32, point| {
                                    if !loose[i] {
                                        return None;
                                    }
                                    let (normal, gap) = hits[i].at(point, || {
                                        frame.contact(
                                            face,
                                            point,
                                            radius + contact_skin,
                                            swept_from.and_then(|start| start[i]),
                                        )
                                    })?;
                                    let depth = body_clearance(i, radius, normal) + contact_skin - gap;
                                    (depth > 0.0).then_some((normal, depth))
                                }
                            });
                            garment.project_with(
                                world,
                                Points { points: positions, previous, radius: radii },
                                alpha,
                                Some(body_clearance),
                                face_contact,
                            )
                        };
                    // The middles go first (a middle that moves takes its guides with it, which can put a guide back:
                    // two rounds), then the guides alone, so that what the last projection leaves is a guide on the
                    // right side and a middle between two of them.
                    for _ in 0..MIDDLE_ROUNDS {
                        fill(probes, points, &HAIR_TOPOLOGY);
                        fill(probes_before, previous, &HAIR_TOPOLOGY);
                        if !project(world, probes, probes_before, probe_radius) {
                            // The same candidates see the same points and velocities on every remaining pass.
                            return;
                        }
                        take(
                            points,
                            previous,
                            probes,
                            probes_before,
                            &HAIR_TOPOLOGY,
                            &mut [[0.0; 3]; SEGMENTS],
                            |guide| HAIR_ANCHORS.contains(&guide),
                            |guide, point, shift| {
                                face_frame.is_none()
                                    || rooted[guide]
                                    || world.allows_surface_push(point, shift, probe_radius[guide], |_| false)
                            },
                        );
                    }
                    project(world, points, previous, &probe_radius[..GUIDES]);
                },
            );
        }
        self.previous_anchors = Some(anchors);
        self.previous_head = Some(*head_world);
        self.moved =
            points.iter().zip(&start).fold(0.0, |most, (now, was)| most.max(math::length(math::sub(*now, *was))));
        if let Some(world) = world {
            world.count_carried(carried);
        }
        carried
    }

    /// Forgets where the hair was: the next update puts it where the head carries it, at rest.
    pub(crate) fn restart(&mut self) {
        (self.previous_anchors, self.previous_head) = (None, None);
        (self.quiet, self.moved) = (0, f32::INFINITY);
    }

    /// Whether no guide moved in the last computed update.
    pub(crate) fn hangs(&self) -> bool {
        self.moved <= SLEEP_MOTION
    }

    /// Whether the hair sleeps this update: the air is `calm`, `world` stands still, no guide moved in the last computed update and
    /// the head carries every guide to where that update had it, all for [`SLEEP_AFTER`] updates running.
    fn sleeps(&mut self, head_world: &Mat4, calm: bool, world: Option<&ColliderWorld>) -> bool {
        let met = core::mem::replace(&mut self.met, world.is_some());
        let still = calm
            && met == self.met
            && self.hangs()
            && world.is_none_or(|world| world.still(SLEEP_MOTION))
            && self.carried(head_world).iter().zip(&self.rest).all(|(carried, rest)| {
                let drift = math::sub(*carried, *rest);
                math::dot(drift, drift) <= SLEEP_DRIFT * SLEEP_DRIFT
            });
        self.quiet = if still { self.quiet.saturating_add(1) } else { 0 };
        self.quiet > SLEEP_AFTER
    }

    /// How far the guides and segment middles of the hair (with the strand's half-width) are inside the room and the body shapes
    /// the hair meets in `world`, as of its last tick.
    pub(crate) fn penetration(&mut self, hair: &Hair, world: &ColliderWorld) -> Penetration {
        fill(&mut self.probes, hair.points(), &HAIR_TOPOLOGY);
        let Some(head) = self.previous_head.as_ref() else { return Penetration::default() };
        let pose = HeadContact::new(*head);
        let frame = self.face.as_ref().zip(pose.as_ref().map(HeadContact::face_frame));
        let front = FrontContact::new(hair.points(), &self.front_offsets, &self.front_rest, || pose.as_ref());
        let clearance = |i, r, normal| front.clearance(i, r, normal);
        world.penetration_with(
            &self.garment,
            Meets::HAIR,
            (&self.probes, &self.probe_radius, &self.probe_loose),
            &[],
            clearance,
            |i, r, p| {
                frame
                    .as_ref()
                    .and_then(|(face, frame)| frame.contact(face, p, r, None))
                    .map_or(0.0, |(normal, gap)| (clearance(i, r, normal) - gap).max(0.0))
            },
        )
    }
}

/// A later pass can reuse the hit if neither the body shapes nor the segment moved the probe.
#[derive(Clone, Copy, Default)]
struct FaceHit {
    point: Option<Vec3>,
    hit: Option<(Vec3, f32)>,
}

impl FaceHit {
    fn at(&mut self, point: Vec3, query: impl FnOnce() -> Option<(Vec3, f32)>) -> Option<(Vec3, f32)> {
        if self.point != Some(point) {
            self.point = Some(point);
            self.hit = query();
        }
        self.hit
    }
}

fn head_rows(head: &Mat4) -> [[f32; 4]; 3] {
    let [x, y, z, _] = shader_rows(head);
    [x, y, z]
}

struct HeadContact {
    world: Mat4,
    inverse: Mat4,
}

impl HeadContact {
    fn new(world: Mat4) -> Option<Self> {
        let inverse = math::inverse(&world).ok()?;
        Some(Self { world, inverse })
    }

    fn face_frame(&self) -> FaceFrame<'_> {
        FaceFrame::new(&self.world, &self.inverse)
    }
}

/// The front strips' pose at the start of the projection. Only strips that touch anything need their matrix.
struct FrontContact<'a, Pose> {
    directions: [Vec3; HAIR_BACK_FIRST],
    offsets: &'a [Vec<Vec3>; HAIR_BACK_FIRST],
    rest: &'a [Vec3; HAIR_BACK_FIRST],
    pose: Pose,
    frames: [OnceCell<Option<Mat4>>; HAIR_BACK_FIRST],
}

impl<'a, Pose: Fn() -> Option<&'a HeadContact>> FrontContact<'a, Pose> {
    fn new(
        points: &[Vec3],
        offsets: &'a [Vec<Vec3>; HAIR_BACK_FIRST],
        rest: &'a [Vec3; HAIR_BACK_FIRST],
        pose: Pose,
    ) -> Self {
        let directions = core::array::from_fn(|i| {
            let (a, b) = HAIR_TOPOLOGY[i];
            math::sub(points[b], points[a])
        });
        Self { directions, offsets, rest, pose, frames: core::array::from_fn(|_| OnceCell::new()) }
    }

    fn clearance(&self, probe: usize, radius: f32, normal: Vec3) -> f32 {
        let strand = if probe >= GUIDES {
            probe - GUIDES
        } else {
            let Some(strand) = HAIR_TOPOLOGY[..HAIR_BACK_FIRST].iter().position(|&(_, tip)| tip == probe) else {
                return radius;
            };
            strand
        };
        let Some(frame) = self.frames.get(strand).and_then(|slot| slot.get_or_init(|| self.frame(strand)).as_ref())
        else {
            return radius;
        };
        directional(&self.offsets[strand], frame, radius, normal)
    }

    fn frame(&self, strand: usize) -> Option<Mat4> {
        if self.offsets[strand].is_empty() {
            return None;
        }
        let pose = (self.pose)()?;
        let rotation = guide_turn(self.rest[strand], self.directions[strand], &pose.inverse);
        rotation.iter().all(|axis| axis.is_finite()).then(|| math::multiply(&rotation, &pose.world))
    }
}

/// Support of the front strip on the side toward the surface (opposite the outward normal).
fn directional(strip: &[Vec3], frame: &Mat4, radius: f32, normal: Vec3) -> f32 {
    // Transform the normal once instead of rotating every strip vertex.
    let inward = transpose_direction(normal, frame).map(|component| -component);
    strip.iter().fold(0.0_f32, |width, &offset| width.max(math::dot(inward, offset))).min(radius)
}

/// The guide a probe belongs to: itself, or the free end of the segment whose middle it is.
fn probe_guide(probe: usize) -> usize {
    if probe < GUIDES { probe } else { HAIR_TOPOLOGY[probe - GUIDES].1 }
}

/// Points, then the middles of the segments `pairs`.
pub(super) fn fill(probes: &mut [Vec3], points: &[Vec3], pairs: &[(usize, usize)]) {
    probes[..points.len()].copy_from_slice(points);
    for (middle, &(a, b)) in probes[points.len()..].iter_mut().zip(pairs) {
        *middle = midpoint(points[a], points[b]);
    }
}

/// Takes a projection's result back. A midpoint moves its free ends only for the contact they have not already
/// resolved. A pinned end cannot move, so the other end takes twice the remaining shift. The midpoint shifts keep
/// the velocities of both ends unchanged. `middles` is scratch, one entry per segment of `pairs`.
#[expect(clippy::too_many_arguments, reason = "the state of the strands is borrowed in parts by its two owners")]
pub(super) fn take(
    points: &mut [Vec3],
    previous: &mut [Vec3],
    probes: &[Vec3],
    probes_before: &[Vec3],
    pairs: &[(usize, usize)],
    middles: &mut [Vec3],
    pinned: impl Fn(usize) -> bool,
    allows: impl Fn(usize, Vec3, Vec3) -> bool,
) {
    let count = points.len();
    for (middle, &(a, b)) in middles.iter_mut().zip(pairs) {
        *middle = midpoint(points[a], points[b]);
    }
    points.copy_from_slice(&probes[..count]);
    previous.copy_from_slice(&probes_before[..count]);
    for (index, &(a, b)) in pairs.iter().enumerate() {
        let target = probes[count + index];
        let push = math::sub(target, middles[index]);
        if push == [0.0; 3] {
            continue;
        }
        let normal = math::normalize(push, f32::EPSILON);
        let remaining = math::dot(math::sub(target, midpoint(points[a], points[b])), normal);
        if remaining <= 0.0 {
            continue;
        }
        let delta = math::scale(normal, remaining);
        if pinned(a) {
            let delta = math::scale(delta, 2.0);
            if allows(b, points[b], delta) {
                shift(points, previous, b, delta);
            }
        } else if allows(a, points[a], delta) && allows(b, points[b], delta) {
            shift(points, previous, a, delta);
            shift(points, previous, b, delta);
        }
    }
}

fn shift(points: &mut [Vec3], previous: &mut [Vec3], guide: usize, delta: Vec3) {
    points[guide] = math::add(points[guide], delta);
    previous[guide] = math::add(previous[guide], delta);
}

/// The share of the half-width the back strands keep from the body: only the thickness of a ribbon lying against the
/// back counts against the body.
const BACK_CLEARANCE_SHARE: f32 = 0.25;
/// Minimum guide-bone weight for a strand to carry a strip vertex, including vertices shared with another bone.
const CARRY_SHARE: f32 = 0.25;

/// Broad clearance in world units and directional front clearances in the head frame.
pub(crate) struct StrandClearance {
    radii: [f32; SEGMENTS],
    front_offsets: [Vec<Vec3>; HAIR_BACK_FIRST],
}

impl StrandClearance {
    /// Explicit mod radii describe isotropic clearance; there is no inferred strip shape.
    pub(crate) fn from_radii(radii: [f32; SEGMENTS]) -> Self {
        Self { radii, front_offsets: core::array::from_fn(|_| Vec::new()) }
    }

    /// Whether the model had any measurable strand.
    pub(crate) fn is_empty(&self) -> bool {
        self.radii.iter().all(|&radius| radius == 0.0)
    }

    /// The imported locks are ribbons: the support facing the centre of the head is smaller than the broad radius.
    #[cfg(test)]
    pub(crate) fn has_thinner_front_contacts(&self, rest: &[Vec3; GUIDES], head: &Mat4) -> bool {
        HAIR_TOPOLOGY.iter().take(HAIR_BACK_FIRST).enumerate().all(|(i, &(_, tip))| {
            let side = [rest[tip][0].signum(), 0.0, 0.0];
            let outward = math::normalize(math::transform_normal(side, head), f32::EPSILON);
            let radius = self.radii[i];
            let support = directional(&self.front_offsets[i], head, radius, outward);
            support > 0.0 && support < radius
        })
    }
}

/// Vertices carried by each strand describe its clearance; the back strands take a share of their width
/// ([`BACK_CLEARANCE_SHARE`]). A model without weighted hair geometry has no inferred clearance.
pub(crate) fn derive_strand_clearance(
    assets: &SceneAssets,
    pose: &PoseState<'_>,
    osaka: usize,
    head: PoseNodeId,
) -> Result<StrandClearance, SceneError> {
    let mut nodes = Vec::with_capacity(GUIDES);
    let mut guides: [Option<Vec3>; GUIDES] = [None; GUIDES];
    for (guide, name) in HAIR_NAMES.iter().enumerate() {
        let node = pose.find_node(osaka, name).ok_or_else(|| {
            let asset = assets.assets.get(osaka).map_or("unknown asset", |asset| asset.name.as_str());
            contract(format!("{asset}/{name}: hair guide transform is missing"))
        })?;
        // The bind matrix maps the bind pose to the origin: the guide stands where its inverse puts the origin.
        // A guide that is not a skin joint (a rigid mesh, an empty) has no bind matrix: it carries no strip, its strand measures 0.
        guides[guide] = bind_position(pose, node).ok();
        nodes.push(node);
    }
    let mut clearance = StrandClearance::from_radii([0.0; SEGMENTS]);
    let Some(scale) = nodes.iter().find_map(|&node| bind_scale(pose, node).ok()) else { return Ok(clearance) };
    let head_bind = pose.bind(head).ok();
    for_each_weighted(assets, pose, osaka, None, |position, lanes| {
        let guide_lanes =
            lanes.iter().filter_map(|&(node, weight)| Some((nodes.iter().position(|&n| n == node)?, weight)));
        for (guide, _) in guide_lanes.filter(|&(_, weight)| weight >= CARRY_SHARE) {
            let Some(strand) = HAIR_TOPOLOGY.iter().position(|&(a, _)| a == guide) else { continue };
            let (a, b) = HAIR_TOPOLOGY[strand];
            let (Some(a), Some(b)) = (guides[a], guides[b]) else { continue };
            let along = math::sub(b, a);
            let distance = math::dot(along, along);
            let from = math::sub(position, a);
            let t = if distance > 0.0 { math::dot(from, along) / distance } else { 0.0 };
            let radial = math::sub(from, math::scale(along, t.clamp(0.0, 1.0)));
            clearance.radii[strand] = clearance.radii[strand].max(math::length(radial));
            if let (Some(offsets), Some(bind)) = (clearance.front_offsets.get_mut(strand), head_bind) {
                let radial = math::transform_normal(radial, bind);
                if !offsets.contains(&radial) {
                    offsets.push(radial);
                }
            }
        }
    })?;
    for (strand, radius) in clearance.radii.iter_mut().enumerate() {
        *radius *= scale * if strand >= HAIR_BACK_FIRST { BACK_CLEARANCE_SHARE } else { 1.0 };
    }
    Ok(clearance)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_front_strip_clears_the_body_on_its_contact_side() {
        let mut shape = StrandClearance::from_radii([4.0; SEGMENTS]);
        shape.front_offsets[0] = vec![[1.0, 0.0, 0.0], [-2.0, 0.0, 0.0], [0.0, 0.0, 4.0]];
        let pose = HeadContact::new(math::IDENTITY);
        let (root, tip) = HAIR_TOPOLOGY[0];
        let mut points = [[0.0; 3]; GUIDES];
        points[tip] = [0.0, 1.0, 0.0];
        let rest = [[0.0, 1.0, 0.0]; HAIR_BACK_FIRST];
        let front = FrontContact::new(&points, &shape.front_offsets, &rest, || pose.as_ref());
        assert_eq!(front.clearance(tip, 4.0, [1.0, 0.0, 0.0]), 2.0);
        assert_eq!(front.clearance(GUIDES, 4.0, [-1.0, 0.0, 0.0]), 1.0);
        assert_eq!(front.clearance(tip, 4.0, [0.0, 0.0, -1.0]), 4.0);

        // The guide, not the head, turns from +Y toward -X. Its inward -X side now faces -Y.
        points[tip] = math::add(points[root], [-1.0, 0.0, 0.0]);
        let front = FrontContact::new(&points, &shape.front_offsets, &rest, || pose.as_ref());
        assert!((front.clearance(tip, 4.0, [0.0, 1.0, 0.0]) - 2.0).abs() < 1e-5);
        let back = HAIR_TOPOLOGY[HAIR_BACK_FIRST].1;
        assert_eq!(front.clearance(back, 1.5, [1.0, 0.0, 0.0]), 1.5);
        let explicit = StrandClearance::from_radii([4.0; SEGMENTS]);
        let front = FrontContact::new(&points, &explicit.front_offsets, &rest, || pose.as_ref());
        assert_eq!(front.clearance(tip, 4.0, [0.0, 1.0, 0.0]), 4.0);
    }

    #[test]
    fn a_hanging_strand_leaves_the_tilt_of_the_head_and_keeps_its_heading() {
        assert_eq!(openosaka_content::physics::HAIR_ROOTS, HAIR_ANCHORS.map(|guide| HAIR_NAMES[guide]));
        let mut rest = [[0.0; 3]; GUIDES];
        for &(a, b) in &HAIR_TOPOLOGY {
            rest[b] = math::add(rest[a], [3.0, -4.0, 0.0]);
        }
        let hair = Hair::new(rest, rest).unwrap();
        let hanging = |share: f32| {
            let clearance = StrandClearance::from_radii([0.2; SEGMENTS]);
            let mut shares = [0.0; ROOTS];
            shares[0] = share;
            ModernHair::new(&hair, rest, clearance, None, crate::physics::colliders::BASE_ACTOR_REFERENCE)
                .hanging(Hang { shares, up: [0.0, 1.0, 0.0] })
        };
        let (root, middle, end) = (HAIR_ANCHORS[0], HAIR_TOPOLOGY[0].1, HAIR_TOPOLOGY[1].1);
        let offset = |points: &[Vec3; GUIDES], a: usize, b: usize| math::sub(points[b], points[a]);
        let close = |a: Vec3, b: Vec3| math::length(math::sub(a, b)) < 1e-4;
        // She lies on her side: the head is turned a quarter about the depth axis.
        let lying = math::local_matrix(&[5.0, 1.0, 0.0, 0.0, 0.0, core::f32::consts::FRAC_PI_2, 1.0, 1.0, 1.0]);
        let followed = hanging(0.0).carried(&lying);
        assert_eq!(
            followed,
            rest.map(|point| math::transform_position(point, &lying)),
            "no share: carried by the head"
        );
        let hung = hanging(1.0).carried(&lying);
        assert!(close(offset(&hung, root, middle), [3.0, -4.0, 0.0]), "{:?}", offset(&hung, root, middle));
        assert!(close(offset(&hung, root, end), [6.0, -8.0, 0.0]), "the lower segment hangs from the upper one");
        assert_eq!(hung[HAIR_TOPOLOGY[2].1], followed[HAIR_TOPOLOGY[2].1], "the other strands follow the head");
        // Half the share leaves half the tilt.
        let half = offset(&hanging(0.5).carried(&lying), root, middle);
        let (full, none) = (offset(&hung, root, middle), offset(&followed, root, middle));
        assert!((math::dot(half, full) - math::dot(half, none)).abs() < 1e-3, "{half:?}");
        // Turning on the spot is no tilt.
        let turned = math::local_matrix(&[0.0, 0.0, 0.0, 0.0, 1.2, 0.0, 1.0, 1.0, 1.0]);
        let (hung, followed) = (hanging(1.0).carried(&turned), hanging(0.0).carried(&turned));
        assert!(close(hung[end], followed[end]), "{:?} against {:?}", hung[end], followed[end]);
    }

    /// Hair at rest is left as it is, and takes up any motion of the head as if it had never slept.
    #[test]
    fn resting_hair_sleeps_until_the_head_moves() {
        use crate::physics::colliders::BASE_ACTOR_REFERENCE;

        let mut rest = [[10.0; 3]; GUIDES];
        for &(a, b) in &HAIR_TOPOLOGY {
            rest[b] = math::add(rest[a], [0.0, -4.0, 0.0]);
        }
        let mut hair = Hair::new(rest, rest).unwrap();
        let mut modern =
            ModernHair::new(&hair, rest, StrandClearance::from_radii([0.2; SEGMENTS]), None, BASE_ACTOR_REFERENCE);
        let mut turn = |hair: &mut Hair, x: f32, winds: &[Wind]| {
            let mut head = math::IDENTITY;
            head[12] = x;
            let before = *hair.points();
            modern.step(hair, HAIR_ANCHORS.map(|i| math::add(rest[i], [x, 0.0, 0.0])), &head, winds, None);
            (modern.quiet > SLEEP_AFTER, before != *hair.points())
        };
        let settled = (0..200).map(|_| turn(&mut hair, 0.0, &[])).position(|(asleep, _)| asleep);
        assert!(settled.is_some_and(|updates| updates < 100), "hair at rest never sleeps");
        assert_eq!(turn(&mut hair, 0.0, &[]), (true, false), "and then nothing moves");
        // A creep too small to see is not followed at once, but adds up to a wake.
        let woke = (1..200).position(|update| !turn(&mut hair, 0.001 * update as f32, &[]).0);
        assert!(woke.is_some_and(|updates| updates <= 51), "a slow drift never wakes it: {woke:?}");
        assert_eq!(turn(&mut hair, 2.0, &[]), (false, true), "a step of the head moves it");
    }

    #[test]
    fn a_relocating_strand_does_not_disable_another_strands_face_sweep() {
        use crate::physics::colliders::BASE_ACTOR_REFERENCE;

        let (root, joint) = HAIR_TOPOLOGY[0];
        let tip = HAIR_TOPOLOGY[1].1;
        let mut rest = [[10.0; 3]; GUIDES];
        rest[root] = [0.5, 0.0, 0.0];
        rest[joint] = [0.5, -1.0, 0.0];
        rest[tip] = [0.5, -2.0, 0.0];
        let start = HAIR_ANCHORS.map(|i| rest[i]);
        let mut moved = start;
        let back_root = HAIR_ANCHORS.len() - 1;
        moved[back_root][0] += 10.0;
        let identity = math::IDENTITY;
        let mut head = identity;
        head[12] = 2.0;
        let solve = |face| {
            let mut hair = Hair::new(rest, rest).unwrap();
            let mut world = ColliderWorld::synthetic(&[], &[], BASE_ACTOR_REFERENCE);
            let clearance = StrandClearance::from_radii([0.2; SEGMENTS]);
            let mut modern = ModernHair::new(&hair, rest, clearance, face, world.reference_length());
            modern.step(&mut hair, start, &identity, &[], Some(&mut world));
            assert_eq!(modern.step(&mut hair, moved, &head, &[], Some(&mut world)), 1);
            hair.points()[tip][0]
        };
        assert!(solve(None) < 1.0, "without a sweep the tip stays behind the moving face");
        assert!(solve(Some(face_wall())) >= 2.2);
    }

    #[test]
    fn the_face_holds_the_loose_segment_without_moving_its_root() {
        use crate::physics::colliders::BASE_ACTOR_REFERENCE;

        let (root, joint) = HAIR_TOPOLOGY[0];
        let tip = HAIR_TOPOLOGY[1].1;
        let mut rest = [[10.0; 3]; GUIDES];
        rest[root] = [0.2, 0.0, 0.0];
        rest[joint] = [-0.1, -1.0, 0.0];
        rest[tip] = [-0.1, -2.0, 0.0];
        let anchors = HAIR_ANCHORS.map(|i| rest[i]);
        let head = math::IDENTITY;
        let face = face_wall();
        let solve = |face| {
            let mut hair = Hair::new(rest, rest).unwrap();
            let mut world = ColliderWorld::synthetic(&[], &[], BASE_ACTOR_REFERENCE);
            let clearance = StrandClearance::from_radii([0.2; SEGMENTS]);
            let mut modern = ModernHair::new(&hair, rest, clearance, face, world.reference_length());
            modern.step(&mut hair, anchors, &head, &[], Some(&mut world));
            *hair.points()
        };
        let without = solve(None);
        let with = solve(Some(face));
        assert!(without[joint][0] < 0.0 && without[tip][0] < 0.0);
        assert!(with[joint][0] >= 0.2 && with[tip][0] >= 0.2, "{with:?}");
        assert!(midpoint(with[root], with[joint])[0] >= 0.2);
        assert_eq!(HAIR_ANCHORS.map(|i| with[i]), anchors);
    }

    #[test]
    fn the_wind_holds_the_free_guides_along_it_and_leaves_the_roots() {
        use crate::physics::colliders::BASE_ACTOR_REFERENCE;

        let (root, joint) = HAIR_TOPOLOGY[0];
        let tip = HAIR_TOPOLOGY[1].1;
        let mut rest = [[10.0; 3]; GUIDES];
        rest[root] = [0.0; 3];
        rest[joint] = [0.0, -1.0, 0.0];
        rest[tip] = [0.0, -2.0, 0.0];
        let anchors = HAIR_ANCHORS.map(|i| rest[i]);
        let head = math::IDENTITY;
        let settle = |wind: Wind| {
            let mut hair = Hair::new(rest, rest).unwrap();
            let clearance = StrandClearance::from_radii([0.2; SEGMENTS]);
            let mut modern = ModernHair::new(&hair, rest, clearance, None, BASE_ACTOR_REFERENCE);
            for _ in 0..200 {
                modern.step(&mut hair, anchors, &head, &[wind], None);
            }
            *hair.points()
        };
        let calm = settle(Wind::CALM);
        let blown = settle(fan_wind(1.0, [1.0, 0.0, 0.0]));
        let half = settle(fan_wind(0.5, [1.0, 0.0, 0.0]));
        assert!(calm[tip][0].abs() < 1e-4, "{calm:?}");
        assert!(blown[tip][0] > 0.2 && blown[joint][0] > 0.1, "{blown:?}");
        assert!(half[tip][0] > 0.0 && half[tip][0] < blown[tip][0]);
        assert!(blown[tip][1] > -2.0 && blown[tip][1] < -1.0, "the rods swing the strand out, they do not stretch it");
        assert_eq!(HAIR_ANCHORS.map(|i| blown[i]), anchors);
    }

    #[test]
    fn the_wind_blows_only_the_strands_in_front_of_the_fan() {
        use crate::physics::colliders::BASE_ACTOR_REFERENCE;

        let (root, joint) = HAIR_TOPOLOGY[0];
        let tip = HAIR_TOPOLOGY[1].1;
        let mut rest = [[10.0; 3]; GUIDES];
        rest[root] = [0.0; 3];
        rest[joint] = [0.0, -1.0, 0.0];
        rest[tip] = [0.0, -2.0, 0.0];
        let anchors = HAIR_ANCHORS.map(|i| rest[i]);
        let head = math::IDENTITY;
        let blown = |wind: Wind| {
            let mut hair = Hair::new(rest, rest).unwrap();
            let clearance = StrandClearance::from_radii([0.2; SEGMENTS]);
            let mut modern = ModernHair::new(&hair, rest, clearance, None, BASE_ACTOR_REFERENCE);
            for _ in 0..200 {
                modern.step(&mut hair, anchors, &head, &[wind], None);
            }
            hair.points()[tip][0]
        };
        let facing = blown(fan_wind(1.0, [1.0, 0.0, 0.0]));
        // The fan turned away, or turned to the side, leaves the strand alone.
        assert!(facing > 0.2, "{facing}");
        assert!(blown(fan_wind(1.0, [-1.0, 0.0, 0.0])).abs() < 1e-4);
        assert!(blown(fan_wind(1.0, [0.0, 1.0, 0.0])).abs() < 1e-4);
        // Out at the edge of the cone the strand is blown less than on the axis.
        let tilted = blown(fan_wind(1.0, [0.939_692_6, 0.342_020_1, 0.0]));
        assert!(tilted > 0.0 && tilted < facing, "{tilted} {facing}");
        // A fan far across the room does not reach it.
        let far = Wind { origin: Some([-5.0 * BASE_ACTOR_REFERENCE, -1.0, 0.0]), ..fan_wind(1.0, [1.0, 0.0, 0.0]) };
        assert!(blown(far).abs() < 1e-4);
    }

    #[test]
    fn the_strands_sway_as_far_as_the_wind_is_strong() {
        use crate::physics::colliders::BASE_ACTOR_REFERENCE;

        let (root, joint) = HAIR_TOPOLOGY[0];
        let tip = HAIR_TOPOLOGY[1].1;
        let mut rest = [[10.0; 3]; GUIDES];
        rest[root] = [0.0; 3];
        rest[joint] = [0.0, -1.0, 0.0];
        rest[tip] = [0.0, -2.0, 0.0];
        let anchors = HAIR_ANCHORS.map(|i| rest[i]);
        let head = math::IDENTITY;
        // How far the tip moves along the wind over a long blow once it has settled, and the least it ever is along it.
        let sway = |wind: f32| {
            let mut hair = Hair::new(rest, rest).unwrap();
            let clearance = StrandClearance::from_radii([0.2; SEGMENTS]);
            let mut modern = ModernHair::new(&hair, rest, clearance, None, BASE_ACTOR_REFERENCE);
            let mut tips = Vec::new();
            for update in 0..400 {
                modern.step(&mut hair, anchors, &head, &[fan_wind(wind, [1.0, 0.0, 0.0])], None);
                if update >= 100 {
                    tips.push(hair.points()[tip][0]);
                }
            }
            let (least, most) =
                (tips.iter().copied().fold(f32::MAX, f32::min), tips.iter().copied().fold(f32::MIN, f32::max));
            (most - least, least)
        };
        let ((calm, _), (half, _), (full, least)) = (sway(0.0), sway(0.5), sway(1.0));
        assert!(calm < 1e-4, "{calm}");
        assert!(half > 0.02 && full > 1.5 * half, "{half} {full}");
        assert!(least > 0.0, "a gust never blows the strand against the wind: {least}");
    }

    /// A fan three units to the side of the strand the tests blow on, level with its middle guide.
    fn fan_wind(strength: f32, axis: Vec3) -> Wind {
        Wind { origin: Some([-3.0, -1.0, 0.0]), axis, strength }
    }

    fn face_wall() -> HairFace {
        let head = math::IDENTITY;
        let wall = [[0.0, -8.0, -8.0], [0.0, 8.0, -8.0], [0.0, 0.0, 8.0]];
        HairFace::new(core::iter::once(wall.map(|p| (p, [1.0, 0.0, 0.0]))), &head, &head).unwrap()
    }
}
