//! `models/<NAME>.particles.toml`: particles that happen once, such as a puff of smoke or a shower of confetti. The
//! build makes a prop model with a node per particle, all shrunk to nothing; [`Burst::tracks`] plays them inside a clip
//! by moving, turning and scaling those nodes, from any frame of the burst's life, so that one burst can go over two
//! clips.

use super::{
    Common, Keys, MAX_COORDINATE, MAX_OWN, MAX_SPEED, RY, RZ, Random, SX, TX, VISIBLE, common, frames, number, parse,
    push_key, refuse, track, vector,
};
use crate::Result;
use crate::anim::FRAMES_PER_SECOND;
use crate::modpack::anim_in::Track;
use crate::modpack::build::{Input, Output};
use crate::modpack::generated::mesh::{self, Mesh, Vec3};
use crate::modpack::generated::{Images, Node, facing_camera, model_glb};
use crate::modpack::reject;
use std::f32::consts::TAU;

/// Longest time over which the particles of a burst are born, in seconds.
const MAX_EMIT: f32 = 60.0;
/// Strongest pull down or up, in units per second squared.
const MAX_GRAVITY: f32 = 10_000.0;
/// Strongest drag, per second.
const MAX_DRAG: f32 = 20.0;
/// Most times a particle grows over its life.
const MAX_GROW: f32 = 20.0;
/// Frames between the keys of a particle in flight.
const STEP: f32 = 3.0;
/// The scale of a particle that waits or is over while the burst goes on: not seen, and still drawn, so that frames are
/// blended across its birth and death.
const WAITING: f32 = 0.04;
/// The scale of a particle outside the burst: the game leaves such a node undrawn.
const UNDRAWN: f32 = 1e-5;
/// Parts of a life spent growing in and shrinking away.
const FADE_IN: f32 = 0.1;
const FADE_OUT: f32 = 0.3;

struct Particle {
    /// Frames after the burst begins.
    born: f32,
    /// Frames it lives.
    life: f32,
    spawn: Vec3,
    velocity: Vec3,
    size: f32,
    /// Radians: how it is turned at birth, and how far it turns per second.
    angle: f32,
    spin: f32,
    /// Where in a swing of the sway it starts, in radians.
    swing: f32,
    colour: usize,
}

/// A burst read from its file.
pub(in crate::modpack) struct Burst {
    /// The model's name, which the node names begin with.
    name: String,
    particles: Vec<Particle>,
    gravity: f32,
    drag: f32,
    grow: f32,
    sway: f32,
    sway_period: f32,
    spins: bool,
    look: super::Look,
}

impl Burst {
    /// The burst of the file `models/<name>.particles.toml` with the text `text`.
    ///
    /// # Errors
    ///
    /// The text is no burst or a value is out of bounds.
    pub(in crate::modpack) fn parse(name: &str, text: &[u8]) -> Result<Self> {
        let raw = parse(text)?;
        refuse(
            &[("position", raw.position.is_some()), ("cycle", raw.cycle.is_some())],
            "is for a decoration that goes on for ever (`decor/<slug>.particles.toml`); a clip places a burst",
        )?;
        if raw.lifetime.is_none() {
            return Err(reject("`lifetime` is missing: the seconds a particle lasts"));
        }
        let Common { count, size, lifetime, velocity, sway, sway_period, spin, seed, look } = common(&raw, MAX_OWN)?;
        let lifetime = lifetime.unwrap_or([1.0; 2]);
        let area = vector("area", raw.area, 0.0, MAX_COORDINATE)?;
        let emit = number("emit", raw.emit, 0.0, 0.0..=MAX_EMIT)?;
        let spread = number("spread", raw.spread, 0.0, 0.0..=MAX_SPEED)?;
        let particles = (0..count)
            .map(|index| {
                let mut random = Random::new(seed, u64::from(index));
                let born = frames(emit * (index as f32 + random.next()) / count as f32);
                let life = frames(random.between(lifetime));
                let spawn = random.in_box(area);
                // A point of the unit ball, so that the particles fly every way.
                let out = loop {
                    let point = random.in_box([2.0; 3]);
                    if mesh::dot(point, point) <= 1.0 {
                        break point;
                    }
                };
                let turns = random.between([0.5, 1.5]) * if random.next() < 0.5 { -1.0 } else { 1.0 };
                Particle {
                    born,
                    life,
                    spawn,
                    velocity: mesh::add(velocity, mesh::scale(out, spread)),
                    size: random.between(size),
                    angle: if spin == 0.0 { 0.0 } else { random.next() * TAU },
                    spin: spin.to_radians() * turns,
                    swing: random.next() * TAU,
                    colour: index as usize % look.colours.len(),
                }
            })
            .collect();
        Ok(Self {
            name: name.to_owned(),
            particles,
            gravity: number("gravity", raw.gravity, 0.0, -MAX_GRAVITY..=MAX_GRAVITY)?,
            drag: number("drag", raw.drag, 0.0, 0.0..=MAX_DRAG)?,
            grow: number("grow", raw.grow, 1.0, 0.0..=MAX_GROW)?,
            sway,
            sway_period,
            spins: spin != 0.0,
            look,
        })
    }

    /// The names of the nodes its tracks drive.
    pub(in crate::modpack) fn node_names(&self) -> impl Iterator<Item = String> {
        let own = (0..self.particles.len()).map(|index| self.node_name(index));
        let spins = own.clone().filter(|_| self.spins).map(|name| format!("{name}Spin"));
        std::iter::once(self.name.clone()).chain(own).chain(spins)
    }

    fn node_name(&self, index: usize) -> String {
        format!("{}P{index}", self.name)
    }

    /// The model: a root `<name>` and a node per particle, shrunk to nothing until a clip drives them.
    fn nodes(&self) -> Vec<Node> {
        let mut quad = Mesh::default();
        mesh::quad(&mut quad, [0.0; 3], [0.5, 0.0, 0.0], [0.0, 0.5, 0.0]);
        let mut nodes = vec![Node::new(self.name.clone(), None)];
        for (index, particle) in self.particles.iter().enumerate() {
            let mut node = Node::new(self.node_name(index), Some(0));
            node.rest[6..].fill(UNDRAWN);
            if self.spins {
                let mut child = Node::new(format!("{}Spin", node.name), Some(nodes.len()));
                child.draw(particle.colour, &quad);
                nodes.push(node);
                nodes.push(child);
            } else {
                node.draw(particle.colour, &quad);
                nodes.push(node);
            }
        }
        nodes
    }

    /// Where `particle` is `age` seconds after its birth, from where the burst is.
    fn place(&self, particle: &Particle, age: f32) -> Vec3 {
        let pull = [0.0, -self.gravity, 0.0];
        let mut place: Vec3 = std::array::from_fn(|axis| {
            let (from, velocity, pull) = (particle.spawn[axis], particle.velocity[axis], pull[axis]);
            if self.drag > 0.0 {
                // The velocity nears the one at which drag holds the pull.
                let settled = pull / self.drag;
                from + settled * age + (velocity - settled) * (1.0 - (-self.drag * age).exp()) / self.drag
            } else {
                from + velocity * age + pull * age * age / 2.0
            }
        });
        place[0] += self.sway * ((TAU * age / self.sway_period + particle.swing).sin() - particle.swing.sin());
        place
    }

    /// The size of `particle` at the part `through` of its life: it grows in, grows on by `grow` and shrinks away.
    fn size(&self, particle: &Particle, through: f32) -> f32 {
        let shown = (through / FADE_IN).min((1.0 - through) / FADE_OUT).clamp(0.0, 1.0);
        (particle.size * (1.0 + (self.grow - 1.0) * through) * shown).max(WAITING)
    }

    /// The tracks that play the burst inside a clip of `period` frames. `start` is the clip's frame on which the burst
    /// begins at `position`; it is below 0 when the burst began in an earlier clip, and the particles are then where
    /// they would have flown to. Every node of the model gets its values for the whole clip, so whatever it did before
    /// does not show.
    ///
    /// # Errors
    ///
    /// The period is not above 0, or a number is not finite or past the room's bounds.
    pub(in crate::modpack) fn tracks(&self, start: f32, position: Vec3, period: f32) -> Result<Vec<Track>> {
        if !(period > 0.0 && period.is_finite() && start.is_finite()) {
            return Err(reject("a burst needs a clip period above 0 and a start frame"));
        }
        let position = crate::modpack::generated::coordinates("the burst's position", position)?;
        // The frames of the clip during which the burst goes on.
        let first = self.particles.iter().map(|p| p.born).fold(f32::INFINITY, f32::min) + start;
        let last = self.particles.iter().map(|p| p.born + p.life).fold(0.0, f32::max) + start;
        let window = [first.max(0.0), last.min(period)];
        let mut tracks = Vec::new();
        let still = |name: &str, component, value, tracks: &mut Vec<Track>| -> Result<()> {
            tracks.push(track(name, component, &[(0.0, value)], period)?);
            Ok(())
        };
        // A node whose visibility the clip writes is put in its place at once; without it the game would blend the
        // burst from wherever it was played last.
        still(&self.name, VISIBLE, 1.0, &mut tracks)?;
        for (axis, &value) in position.iter().enumerate() {
            still(&self.name, TX + axis as u32, value, &mut tracks)?;
        }
        for (index, particle) in self.particles.iter().enumerate() {
            let name = self.node_name(index);
            still(&name, VISIBLE, 1.0, &mut tracks)?;
            let born = start + particle.born;
            let age = |frame: f32| (frame - born).clamp(0.0, particle.life) / FRAMES_PER_SECOND;
            // The frames of the clip on which the particle's flight needs a key.
            let mut flight = vec![0.0];
            let (from, to) = (born.max(0.0), (born + particle.life).min(period));
            if from < to {
                let steps = ((to - from) / STEP).ceil() as u32;
                flight.extend((0..steps).map(|step| from + step as f32 * STEP));
                flight.push(to);
            }
            flight.push(period);
            flight.dedup();
            for axis in 0..3 {
                let mut keys = Keys::new();
                for &frame in &flight {
                    push_key(&mut keys, (frame, self.place(particle, age(frame))[axis]));
                }
                tracks.push(track(&name, TX + axis as u32, &keys, period)?);
            }
            let mut scale = Keys::new();
            if window[0] < window[1] {
                if window[0] > 0.0 {
                    push_key(&mut scale, (0.0, UNDRAWN));
                    push_key(&mut scale, (window[0], UNDRAWN));
                }
                let inside = flight.iter().copied().filter(|&frame| frame > window[0] && frame < window[1]);
                for frame in std::iter::once(window[0]).chain(inside).chain([window[1]]) {
                    let through = (frame - born) / particle.life.max(1.0);
                    push_key(&mut scale, (frame, self.size(particle, through.clamp(0.0, 1.0))));
                }
                if window[1] < period {
                    push_key(&mut scale, (window[1], UNDRAWN));
                    push_key(&mut scale, (period, UNDRAWN));
                }
            } else {
                push_key(&mut scale, (0.0, UNDRAWN));
            }
            for axis in 0..3 {
                tracks.push(track(&name, SX + axis, &scale, period)?);
            }
            still(&name, RY, facing_camera(mesh::add(position, particle.spawn)), &mut tracks)?;
            if self.spins {
                let mut keys = Keys::new();
                for &frame in &flight {
                    push_key(&mut keys, (frame, particle.angle + particle.spin * age(frame)));
                }
                tracks.push(track(&format!("{name}Spin"), RZ, &keys, period)?);
            }
        }
        Ok(tracks)
    }
}

/// The model and images of `models/<NAME>.particles.toml`; `input.stem` is `<NAME>.particles`.
pub(in crate::modpack) fn convert(input: &Input<'_>) -> Result<Vec<Output>> {
    let stem = input.stem.get(..input.stem.len() - ".particles".len()).unwrap_or_default();
    if stem.starts_with("openosaka-mod/") {
        return Err(reject("a decoration of particles is one file: `decor/<slug>.particles.toml`"));
    }
    let name = stem.rsplit('/').next().unwrap_or(stem);
    let burst = Burst::parse(name, &input.bytes)?;
    let mut images = Images::new(input, name);
    let materials = burst.look.materials(&mut images)?;
    let glb = model_glb(name, burst.nodes(), &materials)?;
    let mut outputs = vec![Output { logical: format!("{}/{stem}", input.dir), ext: "glb", bytes: glb, derived: false }];
    outputs.append(&mut images.outputs);
    Ok(outputs)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPARKLE: &str = "count = 8\nlifetime = [0.5, 1]\nemit = 1\nspread = 40\nvelocity = [0, 30, 0]\n\
                           gravity = 60\nspin = 180\ngrow = 2\nsize = 4\n";

    fn burst() -> Burst {
        Burst::parse("SPARK", SPARKLE.as_bytes()).unwrap()
    }

    fn value(tracks: &[Track], node: &str, component: u32, frame: f32) -> f32 {
        let track = tracks.iter().find(|t| t.target == node && t.component == component).unwrap();
        let (mut start, mut value) = (0.0, 0.0);
        for &[duration, delta, base] in &track.segments {
            if frame >= start {
                value = base + delta * ((frame - start) / duration).min(1.0);
            }
            start += duration;
        }
        value
    }

    #[test]
    fn a_burst_over_two_clips_goes_on_where_it_was() {
        let (burst, position) = (burst(), [10.0, 50.0, -20.0]);
        // One clip long enough for all of it, and the same burst cut after 60 frames, 40 of them into its flight.
        let whole = burst.tracks(20.0, position, 260.0).unwrap();
        let first = burst.tracks(20.0, position, 60.0).unwrap();
        let second = burst.tracks(-40.0, position, 200.0).unwrap();
        assert_eq!((first.len(), second.len()), (whole.len(), whole.len()));
        for track in &whole {
            let (node, component) = (&track.target, track.component);
            let end = value(&first, node, component, 59.999);
            let begin = value(&second, node, component, 0.0);
            assert!((end - begin).abs() < 0.05, "{node}.{component}: {end} then {begin} across the clips");
            for frame in 0..199 {
                let (one, two) = (
                    value(&whole, node, component, 60.0 + frame as f32),
                    value(&second, node, component, frame as f32),
                );
                // The keys of the two clips fall on other frames of the flight, and are straight in between.
                assert!((one - two).abs() < 0.5, "{node}.{component} at {frame}: {one} {two}");
            }
        }
    }

    #[test]
    fn a_particle_shows_only_while_it_lives() {
        let burst = burst();
        let tracks = burst.tracks(30.0, [0.0; 3], 240.0).unwrap();
        for (index, particle) in burst.particles.iter().enumerate() {
            let name = burst.node_name(index);
            let scale = |frame| value(&tracks, &name, SX, frame);
            let born = 30.0 + particle.born;
            assert!(scale(0.0) <= UNDRAWN && scale(239.0) <= UNDRAWN, "{name}: seen outside the burst");
            assert!(scale((born + particle.life / 2.0).round()) > 1.0, "{name}: not seen in flight");
            assert!(scale(born + particle.life) <= WAITING * 1.001, "{name}: seen after its death");
        }
    }

    #[test]
    fn a_burst_that_is_over_draws_nothing() {
        let tracks = burst().tracks(-500.0, [0.0; 3], 60.0).unwrap();
        assert!((0..60).all(|frame| value(&tracks, "SPARKP0", SX, frame as f32) <= UNDRAWN));
    }

    #[test]
    fn a_value_out_of_bounds_names_its_field() {
        for (case, text, named) in [
            ("no lifetime", "count = 4", "`lifetime`"),
            ("no particles", "count = 0\nlifetime = 1", "`count`"),
            ("too many", "count = 129\nlifetime = 1", "`count`"),
            ("short life", "count = 1\nlifetime = 0.01", "`lifetime`"),
            ("a position", "count = 1\nlifetime = 1\nposition = [0, 0, 0]", "`position`"),
            ("drag", "count = 1\nlifetime = 1\ndrag = -1", "`drag`"),
            ("shape", "count = 1\nlifetime = 1\nshape = \"star\"", "`shape`"),
            ("shape and image", "count = 1\nlifetime = 1\nshape = \"dot\"\nimage = \"x\"", "`shape`"),
            (
                "seven colours",
                "count = 1\nlifetime = 1\ncolours = [[1,1,1],[1,1,1],[1,1,1],[1,1,1],[1,1,1],[1,1,1],[1,1,1]]",
                "`colours`",
            ),
        ] {
            let message = Burst::parse("X", text.as_bytes()).map(drop).expect_err(case).to_string();
            assert!(message.contains(named), "{case}: {message}");
        }
    }
}
