//! `decor/<slug>.particles.toml`: a decoration that falls or drifts for ever, made of its model, the one clip it loops
//! and its declaration.
//!
//! Every value of the clip is periodic in the cycle, so the loop has no seam, and the cycle divides an hour, so the
//! hour's end does not cut it short. What jumps back does so where it cannot be seen, between two frames on which it is
//! shrunk to nothing on both sides of the jump: a screen that draws between two updates never shows it on its way.
//! A shrunk node stays large enough to be drawn (the game leaves a smaller one out), since a frame with other draws
//! than the one before is not blended with it.
//!
//! Particles that only fall or drift share nodes. The box is cut across the way they move into slabs, one node each,
//! and the slabs follow one another through it; a slab jumps back while it is wholly outside the box. Particles with a
//! `lifetime` or a `spin` have a node each, grow where a life starts and shrink where it ends.

use super::{
    Common, Keys, MAX_OWN, RY, RZ, Random, SX, TX, common, crop, frames, parse, push_key, refuse, track, vector,
};
use crate::Result;
use crate::anim::FRAMES_PER_SECOND;
use crate::modpack::anim_in::{Track, exact_glb};
use crate::modpack::build::{Input, Output, content_error};
use crate::modpack::generated::mesh::{self, Mesh, Placement, Vec3};
use crate::modpack::generated::{Images, MAX_COORDINATE, Node, camera_distance, facing_camera, model_glb, position};
use crate::modpack::reject;
use openosaka_content::anim::decode_glb_anim;
use openosaka_content::model::decode_glb_model;
use openosaka_content::mods::validate_decoration_clip;
use std::f32::consts::TAU;

/// Slabs a box is cut into along the way the particles move, one of them outside the box at any time.
const BANDS: u32 = 8;
/// Speeds of the layers of slabs, so that the particles do not move as one sheet.
const LAYER_SPEEDS: [f32; 3] = [1.0, 0.8, 1.25];
/// Fewer particles than this make one layer.
const FEWEST_FOR_LAYERS: u32 = 48;
/// Most particles that share slabs.
const MAX_SHARED: u32 = 2_000;
/// Shortest time a slab takes from one jump to the next, in seconds.
const SHORTEST_PASS: f32 = 0.5;
/// Seconds of an hour: a cycle divides it.
const HOUR: u32 = 3_600;
/// Longest cycle, in seconds, as a decoration declares at most.
const MAX_CYCLE: u32 = 600;
/// The shortest cycle chosen when the file names none, in seconds.
const SHORTEST_CHOSEN_CYCLE: u32 = 20;
/// How far from the speed asked for a chosen cycle may force the particles.
const SPEED_SLACK: f32 = 0.1;
/// How far from its node a shrunk slab still reaches, in room units: above the reach under which the game leaves a node
/// undrawn, and far under a pixel.
const SHRUNK_REACH: f32 = 0.05;
/// The scale of a shrunk particle of its own, whose quad is one unit wide.
const SHRUNK: f32 = 0.04;
/// Part of a life spent growing, and again shrinking.
const FADE: f32 = 0.15;
/// Most segments of the curves of a loop, 16 bytes each and more in the file.
const MAX_LOOP_SEGMENTS: usize = 500_000;
/// Keys per swing of the sway.
const SWAY_KEYS: f32 = 8.0;

/// The checked file.
struct Fall {
    common: Common,
    position: Vec3,
    area: Vec3,
    /// The axis the particles move most along.
    along: usize,
    /// Their speed along it.
    speed: f32,
    /// The cycle in seconds.
    cycle: u32,
}

impl Fall {
    fn parse(text: &[u8], places: &openosaka_content::Places) -> Result<Self> {
        let raw = parse(text)?;
        refuse(
            &[
                ("emit", raw.emit.is_some()),
                ("spread", raw.spread.is_some()),
                ("gravity", raw.gravity.is_some()),
                ("drag", raw.drag.is_some()),
                ("grow", raw.grow.is_some()),
            ],
            "is for a burst (`models/<NAME>.particles.toml`)",
        )?;
        let own = raw.lifetime.is_some() || raw.spin.is_some_and(|spin| spin != 0.0);
        let common = common(&raw, if own { MAX_OWN } else { MAX_SHARED })?;
        let at = raw.position.as_ref().ok_or_else(|| reject("`position` is missing: the middle of the box"))?;
        let position = position("`position`", at, places)?;
        if raw.area.is_none() {
            return Err(reject("`area` is missing: the size of the box the particles fill"));
        }
        let area = vector("area", raw.area, 0.0, MAX_COORDINATE)?;
        let along = (0..3).fold(
            1,
            |best, axis| {
                if common.velocity[axis].abs() > common.velocity[best].abs() { axis } else { best }
            },
        );
        let speed = common.velocity[along].abs();
        let mut fall = Self { common, position, area, along, speed, cycle: 0 };
        let crosses = fall.common.lifetime.is_none();
        if crosses && speed == 0.0 {
            return Err(reject(
                "`velocity`: particles need one to cross the box; give `lifetime` for particles that stay in place",
            ));
        }
        if crosses && area[along] == 0.0 {
            return Err(reject("`area`: the box has no extent along the way the particles move"));
        }
        let shared = crosses && fall.common.spin == 0.0;
        let passes: Vec<f32> = if shared {
            fall.layers().iter().map(|factor| fall.loop_length() / (speed * factor)).collect()
        } else {
            let life = fall.common.lifetime.map_or_else(|| area[along] / speed, |[_, longest]| longest);
            vec![life]
        };
        if let Some(pass) = passes.iter().find(|pass| **pass < SHORTEST_PASS)
            && crosses
        {
            return Err(reject(format!(
                "`velocity`: the particles cross the box in {pass:.2} s, faster than a loop can show; slow them down or \
                 make the box longer"
            )));
        }
        fall.cycle = choose_cycle(raw.cycle, &passes, shared)?;
        Ok(fall)
    }

    fn layers(&self) -> &'static [f32] {
        if self.common.count < FEWEST_FOR_LAYERS { &LAYER_SPEEDS[..1] } else { &LAYER_SPEEDS }
    }

    /// Depth of one slab.
    fn slab(&self) -> f32 {
        self.area[self.along] / (BANDS - 1) as f32
    }

    /// The way a slab goes from one jump to the next: the box and one slab more, so that it jumps from wholly past the
    /// box to wholly before it.
    fn loop_length(&self) -> f32 {
        self.slab() * BANDS as f32
    }

    /// The period of the clip in frames.
    fn period(&self) -> f32 {
        self.cycle as f32 * FRAMES_PER_SECOND
    }

    /// Sway across the way the particles move, at `frame`, `phase` of a swing into it. A whole number of swings fill the
    /// cycle.
    fn sway(&self, frame: f32, phase: f32) -> f32 {
        let swings = (self.cycle as f32 / self.common.sway_period).round().max(1.0);
        self.common.sway * (TAU * (swings * frame / self.period() + phase)).sin()
    }

    fn sway_axis(&self) -> usize {
        usize::from(self.along == 0)
    }

    /// The frames between two sway keys.
    fn sway_step(&self) -> f32 {
        let swings = (self.cycle as f32 / self.common.sway_period).round().max(1.0);
        (self.period() / swings / SWAY_KEYS).floor().max(1.0)
    }

    /// The frames of `start..=end` at which a path needs a key.
    fn path_frames(&self, start: f32, end: f32) -> impl Iterator<Item = f32> {
        let step = self.sway_step();
        let first = (start / step).floor() + 1.0;
        let count = if self.common.sway == 0.0 { 0 } else { ((end / step).ceil() - first).max(0.0) as u32 };
        std::iter::once(start).chain((0..count).map(move |i| (first + i as f32) * step)).chain(std::iter::once(end))
    }
}

/// The cycle in seconds: the one asked for, or the shortest that divides an hour, holds the longest pass and keeps every
/// layer near its speed.
fn choose_cycle(asked: Option<u32>, passes: &[f32], keep_speed: bool) -> Result<u32> {
    let longest = passes.iter().copied().fold(0.0, f32::max);
    if longest > MAX_CYCLE as f32 {
        return Err(reject(format!(
            "`velocity`: the particles take {longest:.0} s to cross the box or live, and a cycle is at most {MAX_CYCLE} s"
        )));
    }
    let divides = |cycle: u32| (1..=MAX_CYCLE).contains(&cycle) && HOUR.is_multiple_of(cycle);
    if let Some(cycle) = asked {
        if !divides(cycle) {
            let near = (1..=MAX_CYCLE).filter(|&c| divides(c)).min_by_key(|c| c.abs_diff(cycle)).unwrap_or(MAX_CYCLE);
            return Err(reject(format!(
                "`cycle`: {cycle} s does not divide an hour into 1 to {MAX_CYCLE} s; the nearest that does is {near}"
            )));
        }
        if (cycle as f32) < longest * 0.75 {
            return Err(reject(format!(
                "`cycle`: {cycle} s is shorter than the {longest:.0} s the particles take to cross the box or live"
            )));
        }
        return Ok(cycle);
    }
    let fits = |&cycle: &u32| {
        let seconds = cycle as f32;
        divides(cycle)
            && seconds >= longest
            && (!keep_speed
                || passes.iter().all(|pass| ((seconds / pass).round() * pass - seconds).abs() <= seconds * SPEED_SLACK))
    };
    Ok((SHORTEST_CHOSEN_CYCLE..=MAX_CYCLE).find(fits).unwrap_or(MAX_CYCLE))
}

/// The lives of a thing that lives `count` equal lives in `period` frames, the first having started `phase` frames
/// before frame 0: the number of each life and the frames it starts and ends on, from before 0 to past the period.
fn lives(period: f32, count: u32, phase: f32) -> impl Iterator<Item = (u32, f32, f32)> {
    let length = f64::from(period) / f64::from(count);
    // Rounded from the same fraction of a life, the ends of a life repeat every `period` frames.
    let boundary = move |k: u32| (f64::from(k) * length - f64::from(phase)).round() as f32;
    (0..=count).map(move |k| (k % count, boundary(k), boundary(k + 1)))
}

/// Keys of the scale of a thing that is `gone` around the jumps at `start` and `end`, and `full` in between, growing and
/// shrinking over `fade` frames.
fn scale_keys(keys: &mut Keys, [start, end]: [f32; 2], fade: f32, gone: f32, full: f32) {
    for key in [
        (start, gone),
        (start + 1.0, gone),
        (start + 1.0 + fade, full),
        (end - 2.0 - fade, full),
        (end - 2.0, gone),
        (end, gone),
    ] {
        push_key(keys, key);
    }
}

/// The tracks of translation and scale of the node `name`.
fn node_tracks(name: &str, path: &[Keys; 3], scale: &Keys, period: f32, tracks: &mut Vec<Track>) -> Result<()> {
    for (axis, keys) in path.iter().enumerate() {
        tracks.push(track(name, TX + axis as u32, &crop(keys, period), period)?);
    }
    let scale = crop(scale, period);
    for axis in 0..3 {
        tracks.push(track(name, SX + axis, &scale, period)?);
    }
    Ok(())
}

/// Slabs of particles that follow one another through the box.
fn shared(fall: &Fall, nodes: &mut Vec<Node>, tracks: &mut Vec<Track>) -> Result<()> {
    let (period, along, depth) = (fall.period(), fall.along, fall.slab());
    let layers = fall.layers();
    let count = (BANDS * layers.len() as u32) as usize;
    // Where each particle sits: the quads of every slab, each with its distance to the camera.
    let mut quads: Vec<Vec<(f32, usize, Vec3, f32)>> = vec![Vec::new(); count];
    let velocity = fall.common.velocity;
    let drift: Vec3 = velocity.map(|v| v / fall.speed);
    for particle in 0..fall.common.count {
        let mut random = Random::new(fall.common.seed, u64::from(particle));
        let mut middle = random.in_box(fall.area);
        // Where it is when it passes the middle of the box.
        middle[along] = 0.0;
        let deep = (random.next() - 0.5) * depth;
        // With a drift across, the box leans with it: a particle this deep in its slab passes the middle of the box
        // earlier or later than the slab does.
        let ahead = deep * drift[along];
        let local: Vec3 =
            std::array::from_fn(|axis| if axis == along { deep } else { middle[axis] + drift[axis] * ahead });
        let size = random.between(fall.common.size);
        let seen = mesh::add(fall.position, middle);
        quads[particle as usize % count].push((
            camera_distance(seen),
            particle as usize % fall.common.look.colours.len(),
            local,
            size,
        ));
    }
    for (index, mut quads) in quads.into_iter().enumerate() {
        if quads.is_empty() {
            continue;
        }
        let (layer, band) = (index % layers.len(), index / layers.len());
        let name = format!("slab{index}");
        let mut node = Node::new(name.clone(), None);
        quads.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut reach: f32 = 0.0;
        for (_, colour, local, size) in quads {
            let at =
                mesh::add(fall.position, std::array::from_fn(|axis| if axis == along { 0.0 } else { local[axis] }));
            let mut quad = Mesh::default();
            mesh::quad(&mut quad, [0.0; 3], [size / 2.0, 0.0, 0.0], [0.0, size / 2.0, 0.0]);
            quad.place(&Placement::new(local, [0.0, facing_camera(at), 0.0], [1.0; 3]));
            reach = reach.max(mesh::dot(local, local).sqrt());
            node.draw(colour, &quad);
        }
        let gone = (SHRUNK_REACH / reach.max(1.0)).min(1.0);
        nodes.push(node);

        let passes = (fall.cycle as f32 * fall.speed * layers[layer] / fall.loop_length()).round().max(1.0) as u32;
        let phase = (band as f32 + layer as f32 / layers.len() as f32) / BANDS as f32 * (period / passes as f32);
        let swing = Random::new(fall.common.seed, u64::MAX - index as u64).next();
        let mut path: [Keys; 3] = Default::default();
        let mut scale = Keys::new();
        for (_, start, end) in lives(period, passes, phase) {
            for frame in fall.path_frames(start, end) {
                let way = (frame - start) / (end - start) * fall.loop_length();
                // The middle of the slab along the way it moves, from one slab before the box.
                let center = way - fall.area[along] / 2.0 - depth / 2.0;
                for axis in 0..3 {
                    // Node positions are from the decoration's, the middle of the box.
                    let mut value = drift[axis] * center;
                    if axis == fall.sway_axis() {
                        value += fall.sway(frame, swing);
                    }
                    push_key(&mut path[axis], (frame, value));
                }
            }
            scale_keys(&mut scale, [start, end], 0.0, gone, 1.0);
        }
        node_tracks(&name, &path, &scale, period, tracks)?;
    }
    Ok(())
}

/// Particles with a node each.
fn own(fall: &Fall, nodes: &mut Vec<Node>, tracks: &mut Vec<Track>) -> Result<()> {
    let (period, along) = (fall.period(), fall.along);
    let common = &fall.common;
    let drift: Vec3 = if fall.speed == 0.0 { [0.0; 3] } else { common.velocity.map(|v| v / fall.speed) };
    let mut segments = 0;
    for particle in 0..common.count {
        let mut random = Random::new(common.seed, u64::from(particle));
        let life = match common.lifetime {
            Some(range) => random.between(range),
            None => fall.area[along] / fall.speed,
        };
        let count = (fall.cycle as f32 / life).round().max(1.0) as u32;
        let length = period / count as f32;
        let phase = random.next() * length;
        let size = random.between(common.size);
        let turn = common.spin.to_radians() * random.between([0.5, 1.5]) * if random.next() < 0.5 { -1.0 } else { 1.0 };
        let swing = random.next();
        let name = format!("p{particle}");
        let at = nodes.len();
        let mut node = Node::new(name.clone(), None);
        node.rest[6..].fill(SHRUNK);
        nodes.push(node);
        let mut quad = Mesh::default();
        mesh::quad(&mut quad, [0.0; 3], [0.5, 0.0, 0.0], [0.0, 0.5, 0.0]);
        let colour = particle as usize % common.look.colours.len();
        let spins = turn != 0.0;
        if spins {
            let mut child = Node::new(format!("{name}Spin"), Some(at));
            child.draw(colour, &quad);
            nodes.push(child);
        } else {
            nodes[at].draw(colour, &quad);
        }

        let mut path: [Keys; 3] = Default::default();
        let (mut scale, mut yaw, mut spin) = (Keys::new(), Keys::new(), Keys::new());
        for (number, start, end) in lives(period, count, phase) {
            // A life that repeats in the next cycle draws the same.
            let mut random = Random::new(common.seed, (u64::from(particle) + 1) << 32 | u64::from(number));
            let mut spawn = random.in_box(fall.area);
            // What it goes over in one life.
            let gone = if common.lifetime.is_some() {
                common.velocity.map(|v| v * (length / FRAMES_PER_SECOND))
            } else {
                spawn = std::array::from_fn(|axis| {
                    if axis == along {
                        -drift[along] * fall.area[along] / 2.0
                    } else {
                        spawn[axis] - drift[axis] * fall.area[along] / 2.0
                    }
                });
                drift.map(|d| d * fall.area[along])
            };
            let halfway = mesh::add(spawn, mesh::scale(gone, 0.5));
            let facing = facing_camera(mesh::add(fall.position, halfway));
            push_key(&mut yaw, (start, facing));
            push_key(&mut yaw, (end, facing));
            let angle = random.next() * TAU;
            push_key(&mut spin, (start, angle));
            push_key(&mut spin, (end, angle + turn * ((end - start) / FRAMES_PER_SECOND)));
            for frame in fall.path_frames(start, end) {
                let part = (frame - start) / (end - start);
                for axis in 0..3 {
                    let mut value = spawn[axis] + gone[axis] * part;
                    if axis == fall.sway_axis() {
                        value += fall.sway(frame, swing);
                    }
                    push_key(&mut path[axis], (frame, value));
                }
            }
            let fade = (FADE * (end - start)).round().min((end - start - 4.0) / 2.0).floor().max(1.0);
            scale_keys(&mut scale, [start, end], fade, SHRUNK, size);
        }
        let before = tracks.len();
        node_tracks(&name, &path, &scale, period, tracks)?;
        tracks.push(track(&name, RY, &crop(&yaw, period), period)?);
        if spins {
            tracks.push(track(&format!("{name}Spin"), RZ, &crop(&spin, period), period)?);
        }
        segments += tracks[before..].iter().map(|track| track.segments.len()).sum::<usize>();
        if segments > MAX_LOOP_SEGMENTS {
            return Err(reject(format!(
                "the loop needs more than {MAX_LOOP_SEGMENTS} curve segments: use a shorter `cycle`, fewer particles, or a \
                 longer `lifetime` or `sway_period`"
            )));
        }
    }
    Ok(())
}

/// The decoration `<id>:<slug>` of the file in `input`: its model, its clip, its textures and its declaration
/// `decor/<id>/<slug>`.
pub(in crate::modpack) fn decoration(input: &Input<'_>, id: &str, slug: &str) -> Result<Vec<Output>> {
    let fall = Fall::parse(&input.bytes, input.ctx.places())?;
    let name = format!("openosaka-mod/{id}/decor/{slug}");
    let mut images = Images::new(input, &name);
    let materials = fall.common.look.materials(&mut images)?;
    let (mut nodes, mut tracks) = (Vec::new(), Vec::new());
    if fall.common.lifetime.is_none() && fall.common.spin == 0.0 {
        shared(&fall, &mut nodes, &mut tracks)?;
    } else {
        debug_assert!(fall.common.count <= MAX_OWN);
        own(&fall, &mut nodes, &mut tracks)?;
    }
    let model = model_glb(&name, nodes, &materials)?;
    let group = format!("{name}/loop");
    let clip = exact_glb(&group, frames(fall.cycle as f32), "openosaka-import (mod particles)", &tracks)?;
    validate_decoration_clip(
        &decode_glb_model(&name, &model).map_err(content_error)?,
        &decode_glb_anim(&group, &clip).map_err(content_error)?,
    )
    .map_err(content_error)?;
    let [x, y, z] = fall.position;
    let declaration = format!(
        "position = [{x}, {y}, {z}]\ncycle_ticks = {}\n[[animations]]\nclip = \"loop\"\nweight = 1\n",
        frames(fall.cycle as f32)
    );
    let mut outputs = vec![
        Output { logical: format!("models/{name}"), ext: "glb", bytes: model, derived: false },
        Output { logical: format!("anims/{group}"), ext: "glb", bytes: clip, derived: false },
        Output { logical: format!("decor/{id}/{slug}"), ext: "toml", bytes: declaration.into_bytes(), derived: false },
    ];
    outputs.append(&mut images.outputs);
    Ok(outputs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_content::Places;

    fn fall(text: &str) -> Result<Fall> {
        Fall::parse(text.as_bytes(), &Places::default())
    }

    const SNOW: &str =
        "position = [0, 200, 0]\narea = [900, 700, 900]\ncount = 90\nvelocity = [20, -60, 0]\nsway = 10\n";
    const PETALS: &str =
        "position = [0, 100, 0]\narea = [200, 200, 200]\ncount = 6\nvelocity = [0, -30, 0]\nspin = 90\nsway = 8\n";
    const DUST: &str = "position = [0, 100, 0]\narea = [200, 200, 200]\ncount = 6\nlifetime = [2, 5]\nsize = 3\n";

    fn moved(text: &str) -> (Fall, Vec<Node>, Vec<Track>) {
        let fall = fall(text).unwrap();
        let (mut nodes, mut tracks) = (Vec::new(), Vec::new());
        if fall.common.lifetime.is_none() && fall.common.spin == 0.0 {
            shared(&fall, &mut nodes, &mut tracks).unwrap();
        } else {
            own(&fall, &mut nodes, &mut tracks).unwrap();
        }
        (fall, nodes, tracks)
    }

    fn at(track: &Track, frame: f32) -> f32 {
        let mut start = 0.0;
        let mut value = 0.0;
        for &[duration, delta, base] in &track.segments {
            if frame >= start {
                value = base + delta * ((frame - start) / duration).min(1.0);
            }
            start += duration;
        }
        value
    }

    /// At every frame, and between the last and the first, a node either moves a little, or is shrunk on both sides.
    #[test]
    fn a_loop_never_shows_a_jump() {
        for (case, text) in [("shared slabs", SNOW), ("spinning", PETALS), ("lifetimes", DUST)] {
            let (fall, nodes, tracks) = moved(text);
            let period = fall.period() as u32;
            for node in &nodes {
                let of = |component| tracks.iter().find(|t| t.target == node.name && t.component == component);
                let (Some(x), Some(y), Some(scale)) = (of(TX), of(TX + 1), of(SX)) else { continue };
                // A shrunk scale is the smallest the track takes.
                let shrunk = (0..period).map(|f| at(scale, f as f32)).fold(f32::INFINITY, f32::min);
                assert!(shrunk > 0.0, "{case}: a clip may not scale to zero");
                for frame in 0..period {
                    let next = (frame + 1) % period;
                    let step =
                        (at(x, next as f32) - at(x, frame as f32)).hypot(at(y, next as f32) - at(y, frame as f32));
                    let hidden = [frame, next].iter().all(|&f| at(scale, f as f32) <= shrunk * 1.001);
                    assert!(step < 8.0 || hidden, "{case} {}: jumps {step} at frame {frame} in view", node.name);
                }
            }
        }
    }

    #[test]
    fn a_shared_slab_jumps_from_past_the_box_to_before_it() {
        let (fall, nodes, tracks) = moved(SNOW);
        // From the middle of the box, which the decoration's position is.
        let (bottom, top) = (-350.0, 350.0);
        let slab = 700.0 / 7.0;
        for node in &nodes {
            let y = tracks.iter().find(|t| t.target == node.name && t.component == TX + 1).unwrap();
            let heights = &node.parts[0].1.positions;
            let (low, high) =
                heights.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), p| (l.min(p[1]), h.max(p[1])));
            for frame in 1..fall.period() as u32 {
                let (was, is) = (at(y, frame as f32 - 1.0), at(y, frame as f32));
                if is - was > slab {
                    // Quads stick out of their slab by half their size.
                    assert!(was + high <= bottom + 4.0, "{}: jumps while still in the box", node.name);
                    assert!(is + low >= top - 4.0, "{}: lands inside the box", node.name);
                }
            }
        }
    }

    #[test]
    fn the_same_file_gives_the_same_tracks() {
        let values = |text| {
            let (_, nodes, tracks) = moved(text);
            let meshes: Vec<_> = nodes.iter().flat_map(|n| n.parts.iter().map(|p| p.1.positions.clone())).collect();
            (meshes, tracks.into_iter().map(|t| (t.curve, t.segments)).collect::<Vec<_>>())
        };
        assert_eq!(values(SNOW), values(SNOW));
        assert_eq!(values(DUST), values(DUST));
        assert_ne!(values(DUST), values(&format!("{DUST}seed = 2\n")));
    }

    #[test]
    fn a_cycle_divides_an_hour() {
        let chosen = fall(SNOW).unwrap().cycle;
        assert!(HOUR.is_multiple_of(chosen) && (20..=600).contains(&chosen), "{chosen}");
        let asked = fall(&format!("{SNOW}cycle = 40\n")).unwrap().cycle;
        assert_eq!(asked, 40);
    }

    #[test]
    fn a_value_out_of_bounds_names_its_field() {
        let base = |line: &str| format!("position = [0, 0, 0]\narea = [10, 100, 10]\ncount = 10\n{line}\n");
        for (case, text, named) in [
            ("no velocity", base(""), "`velocity`"),
            ("no position", "area = [1, 1, 1]\ncount = 1\nvelocity = [0, -1, 0]".to_owned(), "`position`"),
            ("no area", "position = [0, 0, 0]\ncount = 1\nvelocity = [0, -1, 0]".to_owned(), "`area`"),
            ("flat box", base("velocity = [50, 0, 0]").replace("[10, 100, 10]", "[0, 100, 10]"), "`area`"),
            ("too fast", base("velocity = [0, -5000, 0]"), "`velocity`"),
            ("too slow", base("velocity = [0, -0.1, 0]"), "600"),
            ("odd cycle", base("velocity = [0, -10, 0]\ncycle = 7"), "`cycle`"),
            ("short cycle", base("velocity = [0, -1, 0]\ncycle = 10"), "`cycle`"),
            ("too many of its own", base("lifetime = 2").replace("count = 10", "count = 500"), "`count`"),
            ("a burst field", base("velocity = [0, -10, 0]\ngravity = 3"), "`gravity`"),
            ("unknown", base("velocity = [0, -10, 0]\nwind = 3"), "wind"),
            ("size order", base("velocity = [0, -10, 0]\nsize = [4, 2]"), "`size`"),
            ("both colours", base("velocity = [0, -10, 0]\ncolour = [1, 1, 1]\ncolours = [[1, 1, 1]]"), "`colours`"),
        ] {
            let message = fall(&text).map(|fall| fall.cycle).expect_err(case).to_string();
            assert!(message.contains(named), "{case}: {message}");
        }
    }
}
