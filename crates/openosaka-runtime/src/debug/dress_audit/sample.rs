//! Measuring the dress at one instant (M1 to M4 and the legs' L) and the observer that samples a run.

use openosaka_core::math::{length, scale, sub};

use super::exposure::{Body, in_sight};
use super::geometry::{
    box_of, boxes_meet, hit_ray, nearest_hit, point_segment_distance, segment_triangle_distance, triangle_boxes, unit,
};
use super::{
    COVER_RAY, Cfg, DEPTH_SEEN, Deep, GROUP_NONE, Group, HOPS, Mode, Moment, Observer, PIERCE_RAY, PIERCE_SHALLOW,
    PIERCED_TRIANGLE, RUN_EDGES, Role, RowSample, RunOut, STILL_BODY, Sample, Setup, Snap, V,
};
use crate::debug::audit::{AuditError, nearest_rank};
use crate::world::Autonomous;
use crate::world::physics;
use openosaka_scene::physics::BodyWitness;

/// An audit error for a scene that cannot be observed.
pub(super) fn observe_error(cause: impl std::fmt::Display) -> AuditError {
    AuditError::Observe { cause: cause.to_string() }
}

/// The body witness of `world` (`kept`, or a new one) brought up to the world's current update.
pub(super) fn observed_witness(
    world: &mut Autonomous<'_>,
    kept: Option<BodyWitness>,
) -> Result<BodyWitness, AuditError> {
    let mut witness = match kept {
        Some(witness) => witness,
        None => world.scene.body_witness().map_err(observe_error)?,
    };
    world.scene.observe_body(&mut witness).map_err(observe_error)?;
    Ok(witness)
}

/// The points and the loose flags of the cloth `cloth` of `world`.
pub(super) fn cloth_state(world: &Autonomous<'_>, cloth: usize) -> Result<(Vec<V>, Vec<bool>), AuditError> {
    world
        .scene
        .cloth_states()
        .nth(cloth)
        .map(|(points, loose)| (points.to_vec(), loose.to_vec()))
        .ok_or_else(|| observe_error(format!("the world has no cloth state {cloth}")))
}

pub(super) fn bucket(length: u32) -> usize {
    RUN_EDGES.iter().position(|&edge| length <= edge).unwrap_or(RUN_EDGES.len())
}

impl<'a> Observer<'a> {
    pub(super) fn new(setup: &'a Setup, cfg: &Cfg, mode: Mode, group: Group, id: u32) -> Self {
        Self {
            setup,
            every: cfg.every,
            mode,
            group,
            id,
            witness: None,
            count: 0,
            clips: Vec::new(),
            samples: Vec::new(),
            hidden: 0,
            runs: Vec::new(),
            last_sampled: None,
            deep: Deep::default(),
            cur_clip: 0,
            from_clip: 0,
            snap: None,
        }
    }

    /// One update of the world was run: note its clip and, every `every` updates, measure the dress; the update before a
    /// measured one is snapshotted for the jitter.
    pub(super) fn after(&mut self, world: &mut Autonomous<'_>) -> Result<(), AuditError> {
        self.count += 1;
        let clip = world.sim.controller().current().map_or(0, |i| u16::try_from(i + 1).unwrap_or(u16::MAX));
        self.clips.push(clip);
        if clip != 0 && clip != self.cur_clip {
            self.from_clip = self.cur_clip;
            self.cur_clip = clip;
        }
        if self.count.is_multiple_of(self.every) {
            self.sample(world)?;
        }
        if (self.count + 1).is_multiple_of(self.every) {
            self.snapshot(world)?;
        }
        Ok(())
    }

    /// The points of the dress and the body capsules of this update, kept for the next one.
    fn snapshot(&mut self, world: &mut Autonomous<'_>) -> Result<(), AuditError> {
        let witness = observed_witness(world, self.witness.take())?;
        let (points, _) = cloth_state(world, self.setup.cloth)?;
        let bodies = witness.capsules().iter().map(|c| (c.a, c.b, c.radius)).collect();
        self.witness = Some(witness);
        self.snap = Some(Snap { update: self.count, points, bodies });
        Ok(())
    }

    /// Measures the dress now.
    fn sample(&mut self, world: &mut Autonomous<'_>) -> Result<(), AuditError> {
        let setup = self.setup;
        let views = world.scene.cloth_views().map_err(observe_error)?;
        if !views[setup.cloth].drawn {
            self.hidden += 1;
            self.last_sampled = None;
            return Ok(());
        }
        let witness = observed_witness(world, self.witness.take())?;
        let (points, loose) = cloth_state(world, setup.cloth)?;
        let view = &views[setup.cloth];
        let helpers = view.helpers.ok_or_else(|| observe_error("the dress has no helper colliders"))?;
        let capsules = witness.capsules();
        let mut shapes: Vec<(V, V, f32)> = capsules.iter().map(|c| (c.a, c.b, c.radius)).collect();
        shapes.extend(helpers);
        let instant = Moment {
            points: &points,
            loose: &loose,
            rigid: &view.rigid,
            shapes,
            skin: witness.skin(),
            body: witness.triangles(),
        };
        let reach = physics::cloth_pieces(world).get(setup.cloth).map_or(0.0, |piece| piece.reach);
        let solver_depth =
            world.scene.cloth_penetrations().and_then(|found| found.get(setup.cloth).map(|p| p.body)).unwrap_or(0.0);
        let deviation = physics::body_deviation(world).max;
        let continues = self.last_sampled == Some(self.count - self.every);
        self.last_sampled = Some(self.count);
        if !continues || self.runs.len() != points.len() * setup.rows.len() {
            self.close_runs();
            self.runs = vec![0; points.len() * setup.rows.len()];
        }
        let mut sample = measure(setup, &instant, &mut self.runs, &mut self.deep, self.count);
        sample.group = self.group;
        sample.id = self.id;
        sample.update = self.count;
        sample.clip = *self.clips.last().unwrap_or(&0);
        sample.reach = reach;
        sample.solver_depth = solver_depth;
        sample.deviation = deviation;
        sample.from = self.from_clip;
        if let Some(snap) = self.snap.take().filter(|snap| snap.update + 1 == self.count) {
            let bodies: Vec<(V, V, f32)> = capsules.iter().map(|c| (c.a, c.b, c.radius)).collect();
            let body_moved = bodies.len() != snap.bodies.len()
                || bodies.iter().zip(&snap.bodies).any(|(now, before)| {
                    length(sub(now.0, before.0)).max(length(sub(now.1, before.1))).max((now.2 - before.2).abs())
                        > STILL_BODY
                });
            let mut moved: Vec<f32> =
                (0..points.len()).filter(|&i| loose[i]).map(|i| length(sub(points[i], snap.points[i]))).collect();
            if !body_moved && !moved.is_empty() {
                moved.sort_by(f32::total_cmp);
                sample.still = true;
                sample.jit_mean = moved.iter().sum::<f32>() / moved.len() as f32;
                sample.jit_max = moved[moved.len() - 1];
                sample.jit_p99 = nearest_rank(&moved, 0.99);
            }
        }
        self.witness = Some(witness);
        self.samples.push(sample);
        Ok(())
    }

    /// The runs still open end here (the world, or the continuity of the samples, ended).
    fn close_runs(&mut self) {
        let rows = self.setup.rows.len().max(1);
        for (k, &run) in self.runs.iter().enumerate() {
            if run > 0 && self.setup.rows[k % rows].role == Role::Collider {
                self.deep.runs[bucket(run)] += 1;
            }
        }
        self.runs.clear();
    }

    pub(super) fn finish(mut self) -> RunOut {
        self.close_runs();
        RunOut {
            mode: self.mode,
            group: self.group,
            id: self.id,
            samples: self.samples,
            clips: self.clips,
            hidden: self.hidden,
            deep: self.deep,
        }
    }
}

/// Measures one instant (see the module documentation): M1, M2, M3 and M4.
fn measure(setup: &Setup, now: &Moment<'_>, runs: &mut [u32], deep: &mut Deep, update: u32) -> Sample {
    let rows = setup.rows.len();
    let mut sample = Sample {
        group: Group::Natural,
        id: 0,
        update,
        clip: 0,
        pts_seen: 0,
        pts_push: 0,
        depth_max: 0.0,
        stuck: 0,
        helper_pts_push: 0,
        helper_depth_max: 0.0,
        solver_depth: 0.0,
        tris: 0,
        between: 0,
        tri_depth: 0.0,
        helper_tris: 0,
        helper_tri_depth: 0.0,
        rows: vec![RowSample::default(); rows],
        covered: 0,
        pierced: 0,
        bare: 0,
        pierced_pct: 0.0,
        bare_pct: 0.0,
        bad_pct: 0.0,
        shallow_pct: 0.0,
        by_group: vec![[0; 3]; setup.groups.len()],
        hips_seen: 0.0,
        pokes_seen: 0,
        hem_mean: 0.0,
        hem_max: 0.0,
        hem_rise: 0.0,
        reach: 0.0,
        deviation: 0.0,
        l1_seen: 0,
        l1_push: 0,
        l1_depth: 0.0,
        l_stuck: 0,
        l2_tris: 0,
        l2_depth: 0.0,
        stretch_125: 0.0,
        stretch_150: 0.0,
        stretch_max: 0.0,
        still: false,
        jit_mean: 0.0,
        jit_max: 0.0,
        jit_p99: 0.0,
        from: 0,
    };
    // M1: points against capsules.
    let mut seen = vec![false; now.points.len()];
    let mut pushed = vec![false; now.points.len()];
    let mut helper_pushed = vec![false; now.points.len()];
    let mut leg_seen = vec![false; now.points.len()];
    let mut leg_pushed = vec![false; now.points.len()];
    for (i, &p) in now.points.iter().enumerate().filter(|(i, _)| now.loose[*i]) {
        for (r, row) in setup.rows.iter().enumerate() {
            let (a, b, radius) = now.shapes[r];
            let depth = radius - point_segment_distance(p, a, b);
            let stat = &mut sample.rows[r];
            stat.pt_max = stat.pt_max.max(depth);
            stat.pts_seen += u16::from(depth > DEPTH_SEEN);
            let is_deep = depth > setup.max_push;
            stat.pts_push += u16::from(is_deep);
            let run = &mut runs[i * rows + r];
            if is_deep {
                *run += 1;
                if row.role == Role::Collider {
                    deep.instances += 1;
                    if *run > deep.longest.0 {
                        deep.longest = (*run, i, r, update);
                    }
                    deep.points.insert(i);
                }
            } else if *run > 0 {
                if row.role == Role::Collider {
                    deep.runs[bucket(*run)] += 1;
                }
                *run = 0;
            }
            match row.role {
                Role::Collider => {
                    seen[i] |= depth > DEPTH_SEEN;
                    pushed[i] |= is_deep;
                    sample.depth_max = sample.depth_max.max(depth);
                    sample.stuck = sample.stuck.max(*run);
                }
                Role::Helper => {
                    helper_pushed[i] |= is_deep;
                    sample.helper_depth_max = sample.helper_depth_max.max(depth);
                }
                Role::Excluded | Role::Other => {}
            }
            if row.leg && setup.eligible[i] {
                leg_seen[i] |= depth > DEPTH_SEEN;
                leg_pushed[i] |= is_deep;
                sample.l1_depth = sample.l1_depth.max(depth);
                sample.l_stuck = sample.l_stuck.max(*run);
            }
        }
    }
    sample.pts_seen = seen.iter().filter(|s| **s).count() as u32;
    sample.pts_push = pushed.iter().filter(|s| **s).count() as u32;
    sample.helper_pts_push = helper_pushed.iter().filter(|s| **s).count() as u32;
    sample.l1_seen = leg_seen.iter().filter(|s| **s).count() as u32;
    sample.l1_push = leg_pushed.iter().filter(|s| **s).count() as u32;
    for (i, _) in pushed.iter().enumerate().filter(|(_, p)| **p) {
        deep.by_hop[(setup.hops[i] as usize).min(HOPS - 1)] += 1;
    }

    // M2: triangles against capsules.
    let boxes = triangle_boxes(now.points, &setup.triangles);
    let mut pierced_tri = vec![false; setup.triangles.len()];
    let mut between_tri = vec![false; setup.triangles.len()];
    let mut helper_tri = vec![false; setup.triangles.len()];
    let mut leg_tri = vec![false; setup.triangles.len()];
    for (r, row) in setup.rows.iter().enumerate() {
        let (a, b, radius) = now.shapes[r];
        let reach = box_of(&[a, b]);
        let capsule_box = [reach[0].map(|v| v - radius), reach[1].map(|v| v + radius)];
        for (t, tri) in setup.triangles.iter().enumerate() {
            if !boxes_meet(&boxes[t], &capsule_box) {
                continue;
            }
            let [pa, pb, pc] = tri.map(|i| now.points[i as usize]);
            let depth = radius - segment_triangle_distance(a, b, pa, pb, pc);
            let stat = &mut sample.rows[r];
            stat.tri_max = stat.tri_max.max(depth);
            if depth <= PIERCED_TRIANGLE {
                continue;
            }
            stat.tri_over += 1;
            let between = [pa, pb, pc].iter().all(|&v| radius - point_segment_distance(v, a, b) <= 0.0);
            stat.tri_between += u16::from(between);
            match row.role {
                Role::Collider => {
                    pierced_tri[t] = true;
                    between_tri[t] |= between;
                    sample.tri_depth = sample.tri_depth.max(depth);
                }
                Role::Helper => {
                    helper_tri[t] = true;
                    sample.helper_tri_depth = sample.helper_tri_depth.max(depth);
                }
                Role::Excluded | Role::Other => {}
            }
            if row.leg && setup.free_tri[t] {
                leg_tri[t] = true;
                sample.l2_depth = sample.l2_depth.max(depth);
            }
        }
    }
    sample.tris = pierced_tri.iter().filter(|t| **t).count() as u32;
    sample.between = between_tri.iter().filter(|t| **t).count() as u32;
    sample.helper_tris = helper_tri.iter().filter(|t| **t).count() as u32;
    sample.l2_tris = leg_tri.iter().filter(|t| **t).count() as u32;

    // Stretch: the links against their rest length.
    let (mut over_125, mut over_150) = (0_u32, 0_u32);
    for &(a, b, rest) in &setup.links {
        let ratio = length(sub(now.points[a as usize], now.points[b as usize])) / rest;
        over_125 += u32::from(ratio > 1.25);
        over_150 += u32::from(ratio > 1.5);
        sample.stretch_max = sample.stretch_max.max(ratio);
    }
    let links = setup.links.len().max(1) as f32;
    sample.stretch_125 = 100.0 * over_125 as f32 / links;
    sample.stretch_150 = 100.0 * over_150 as f32 / links;

    // M3: the vertices the dress covered at rest, and M5: which of the uncovered ones are in sight.
    let mut shallow = 0_u32;
    let (mut hips, mut hips_seen) = (0_u32, 0_u32);
    let mut body = None;
    for &v in &setup.mask {
        let (position, normal) = now.skin[v as usize];
        let normal = unit(normal);
        let behind = scale(normal, -1.0);
        let state = if hit_ray(position, normal, COVER_RAY, now.points, &setup.triangles, &boxes) {
            0
        } else if let Some(depth) = nearest_hit(position, behind, PIERCE_RAY, now.points, &setup.triangles, &boxes) {
            shallow += u32::from(depth <= PIERCE_SHALLOW);
            1
        } else {
            2
        };
        match state {
            0 => sample.covered += 1,
            1 => sample.pierced += 1,
            _ => sample.bare += 1,
        }
        let group = setup.group_of[v as usize];
        let hip = group != GROUP_NONE && setup.hips[usize::from(group)];
        hips += u32::from(hip);
        if state == 1 || (state == 2 && hip) {
            let body = body.get_or_insert_with(|| Body::of(now));
            let seen = in_sight(setup, now, &boxes, body, (position, normal));
            hips_seen += u32::from(hip && seen);
            sample.pokes_seen += u32::from(state == 1 && seen);
        }
        if group != GROUP_NONE {
            sample.by_group[usize::from(group)][state] += 1;
        }
    }
    sample.hips_seen = 100.0 * hips_seen as f32 / hips.max(1) as f32;
    let total = setup.mask.len().max(1) as f32;
    sample.pierced_pct = 100.0 * sample.pierced as f32 / total;
    sample.bare_pct = 100.0 * sample.bare as f32 / total;
    sample.bad_pct = sample.pierced_pct + sample.bare_pct;
    sample.shallow_pct = 100.0 * shallow as f32 / total;

    // M4: the hem.
    if !setup.hem.is_empty() {
        let n = setup.hem.len() as f32;
        for &i in &setup.hem {
            let off = sub(now.points[i], now.rigid[i]);
            let distance = length(off);
            sample.hem_mean += distance / n;
            sample.hem_max = sample.hem_max.max(distance);
            sample.hem_rise += off[1] / n;
        }
    }
    sample
}
