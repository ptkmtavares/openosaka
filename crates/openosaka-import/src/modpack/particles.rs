//! Particles made at build time: a model of flat quads and ordinary node tracks, so nothing new runs in the game.
//! [`looping`] makes a room decoration that falls or drifts for ever out of `decor/<slug>.particles.toml`;
//! [`burst`] makes a prop model out of `models/<NAME>.particles.toml` and the tracks that play it in a clip.
//! All chance comes from the file's `seed`, so the same file gives the same bytes.

mod burst;
mod looping;

pub(in crate::modpack) use burst::Burst;
pub(in crate::modpack) use burst::convert;
pub(in crate::modpack) use looping::decoration;

use super::anim_in::{Track, keyed_segments};
use super::generated::mesh::Vec3;
use super::generated::shapes::{colour, glow};
use super::generated::{Images, MAX_COORDINATE, Material};
use super::reject;
use crate::Result;
use crate::anim::{FRAMES_PER_SECOND, PLAIN_NODE_TARGET};
use serde::Deserialize;

/// Most bytes of a file.
const MAX_BYTES: usize = 16 * 1024;
/// Most particles that each move on a node of their own, and so cost a draw each.
const MAX_OWN: u32 = 128;
/// Most colours the particles are dealt.
const MAX_COLOURS: usize = 6;
/// Fastest drift or spread, in units per second.
const MAX_SPEED: f32 = 5_000.0;
/// Largest side of a particle.
const MAX_SIZE: f32 = 1_000.0;
/// Fastest spin, in degrees per second.
const MAX_SPIN: f32 = 3_600.0;
/// Shortest and longest life of a particle, in seconds.
const LIFETIME: std::ops::RangeInclusive<f32> = 0.25..=600.0;
/// Shortest and longest sway period, in seconds.
const SWAY_PERIOD: std::ops::RangeInclusive<f32> = 0.5..=60.0;

/// The components of a node track: translation, rotation, scale, and whether the node shows.
const TX: u32 = 0;
const RY: u32 = 4;
const RZ: u32 = 5;
const SX: u32 = 6;
const VISIBLE: u32 = 13;

/// Every field of both kinds of file; each kind refuses the fields of the other.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    count: u32,
    size: Option<toml::Value>,
    lifetime: Option<toml::Value>,
    area: Option<[f32; 3]>,
    velocity: Option<[f32; 3]>,
    sway: Option<f32>,
    sway_period: Option<f32>,
    spin: Option<f32>,
    seed: Option<u32>,
    colour: Option<Vec<f32>>,
    colours: Option<Vec<Vec<f32>>>,
    image: Option<String>,
    shape: Option<String>,
    unlit: Option<bool>,
    emissive: Option<[f32; 3]>,
    effect: Option<String>,
    // A decoration that goes on for ever.
    position: Option<toml::Value>,
    cycle: Option<u32>,
    // A burst a clip plays.
    emit: Option<f32>,
    spread: Option<f32>,
    gravity: Option<f32>,
    drag: Option<f32>,
    grow: Option<f32>,
}

/// What both kinds of particles share, checked.
struct Common {
    count: u32,
    size: [f32; 2],
    lifetime: Option<[f32; 2]>,
    velocity: Vec3,
    sway: f32,
    sway_period: f32,
    /// Degrees per second.
    spin: f32,
    seed: u32,
    look: Look,
}

/// How the particles are drawn.
struct Look {
    colours: Vec<[f32; 4]>,
    image: Option<String>,
    /// The built-in soft dot when there is no image; else a flat square.
    dot: bool,
    glow: [f32; 3],
    effect: Option<String>,
}

impl Look {
    /// A material per colour.
    fn materials(&self, images: &mut Images<'_, '_>) -> Result<Vec<Material>> {
        let image = match &self.image {
            Some(name) => Some(images.mods_own("`image`", name)?),
            None if self.dot => Some(images.dot()?),
            None => None,
        };
        Ok(self
            .colours
            .iter()
            .enumerate()
            .map(|(i, &rgba)| Material {
                name: format!("c{i}"),
                rgba,
                image: image.clone(),
                glow: self.glow,
                effect: self.effect.clone(),
            })
            .collect())
    }
}

fn parse(bytes: &[u8]) -> Result<Raw> {
    if bytes.len() > MAX_BYTES {
        return Err(reject(format!("the file exceeds {MAX_BYTES} bytes")));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| reject("not UTF-8"))?;
    toml::from_str(text).map_err(|error| reject(error.to_string()))
}

/// A number, or `[min, max]`, each within `bounds`.
fn range(field: &str, value: &toml::Value, bounds: std::ops::RangeInclusive<f32>) -> Result<[f32; 2]> {
    let range: Option<[f32; 2]> = match value.clone().try_into::<f32>() {
        Ok(both) => Some([both; 2]),
        Err(_) => value.clone().try_into::<Vec<f32>>().ok().and_then(|list| list.try_into().ok()),
    };
    range.filter(|[low, high]| low <= high && bounds.contains(low) && bounds.contains(high)).ok_or_else(|| {
        reject(format!("`{field}`: a number or `[min, max]` from {} to {}", bounds.start(), bounds.end()))
    })
}

fn number(field: &str, value: Option<f32>, default: f32, bounds: std::ops::RangeInclusive<f32>) -> Result<f32> {
    let value = value.unwrap_or(default);
    if bounds.contains(&value) {
        Ok(value)
    } else {
        Err(reject(format!("`{field}`: from {} to {}", bounds.start(), bounds.end())))
    }
}

fn vector(field: &str, value: Option<[f32; 3]>, low: f32, high: f32) -> Result<Vec3> {
    let value = value.unwrap_or_default();
    if value.iter().all(|v| (low..=high).contains(v)) {
        Ok(value)
    } else {
        Err(reject(format!("`{field}`: three numbers from {low} to {high}")))
    }
}

/// The checked fields both kinds share, `count` at most `max`.
fn common(raw: &Raw, max: u32) -> Result<Common> {
    if raw.count == 0 || raw.count > max {
        return Err(reject(format!("`count`: 1 to {max}")));
    }
    let size = match &raw.size {
        Some(value) => range("size", value, 0.05..=MAX_SIZE)?,
        None => [4.0; 2],
    };
    let lifetime = raw.lifetime.as_ref().map(|value| range("lifetime", value, LIFETIME)).transpose()?;
    let colours = match (&raw.colour, &raw.colours) {
        (Some(_), Some(_)) => return Err(reject("give `colour` or `colours`, not both")),
        (colour_of_all, None) => vec![colour("`colour`", colour_of_all.as_deref())?],
        (None, Some(list)) => {
            if list.is_empty() || list.len() > MAX_COLOURS {
                return Err(reject(format!("`colours`: 1 to {MAX_COLOURS} colours")));
            }
            list.iter().map(|value| colour("`colours`", Some(value))).collect::<Result<_>>()?
        }
    };
    let dot = match raw.shape.as_deref() {
        None | Some("dot") => true,
        Some("square") => false,
        Some(_) => return Err(reject("`shape`: \"dot\" or \"square\"")),
    };
    if raw.image.is_some() && raw.shape.is_some() {
        return Err(reject("`shape` is for particles without an `image`"));
    }
    // Snow, sparks and paper show their own colour unless told otherwise.
    let unlit = raw.unlit.unwrap_or(raw.emissive.is_none());
    Ok(Common {
        count: raw.count,
        size,
        lifetime,
        velocity: vector("velocity", raw.velocity, -MAX_SPEED, MAX_SPEED)?,
        sway: number("sway", raw.sway, 0.0, 0.0..=MAX_COORDINATE)?,
        sway_period: number("sway_period", raw.sway_period, 4.0, SWAY_PERIOD)?,
        spin: number("spin", raw.spin, 0.0, -MAX_SPIN..=MAX_SPIN)?,
        seed: raw.seed.unwrap_or(1),
        look: Look {
            colours,
            image: raw.image.clone(),
            dot,
            glow: glow("the particles", unlit, raw.emissive)?,
            effect: raw.effect.clone(),
        },
    })
}

/// Refuses the fields of the other kind of file.
fn refuse(given: &[(&str, bool)], why: &str) -> Result<()> {
    match given.iter().find(|(_, given)| *given) {
        Some((field, _)) => Err(reject(format!("`{field}` {why}"))),
        None => Ok(()),
    }
}

/// The splitmix64 generator: all chance in a particle file, from its seed.
struct Random(u64);

impl Random {
    /// The stream of `seed` for thing number `of` (a particle, or a particle in one of its lives).
    fn new(seed: u32, of: u64) -> Self {
        let mut random = Self(u64::from(seed) << 32 ^ of.wrapping_mul(0x2545_F491_4F6C_DD1D));
        random.next();
        random
    }

    /// From 0 up to 1.
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        // The high 24 bits fill an `f32`'s precision.
        ((mixed ^ (mixed >> 31)) >> 40) as f32 / (1u32 << 24) as f32
    }

    fn between(&mut self, [low, high]: [f32; 2]) -> f32 {
        low + (high - low) * self.next()
    }

    /// A point of the box of `size` around the origin.
    fn in_box(&mut self, size: Vec3) -> Vec3 {
        size.map(|side| (self.next() - 0.5) * side)
    }
}

/// `(frame, value)` keys: linear between them, two on one frame make a jump.
type Keys = Vec<(f32, f32)>;

/// Adds a key, dropping the one before it when it lies on the line from the one before that.
fn push_key(keys: &mut Keys, (frame, value): (f32, f32)) {
    if let [.., (first_frame, first), (middle_frame, middle)] = keys[..]
        && first_frame < middle_frame
        && middle_frame < frame
    {
        let on_line = first + (value - first) * ((middle_frame - first_frame) / (frame - first_frame));
        if (on_line - middle).abs() <= 1e-4 {
            keys.pop();
        }
    }
    if keys.last() != Some(&(frame, value)) {
        keys.push((frame, value));
    }
}

/// The value of `keys` at `frame`, taking the side of a jump named by `after`.
fn sample(keys: &[(f32, f32)], frame: f32, after: bool) -> f32 {
    let next = keys.partition_point(|&(at, _)| if after { at <= frame } else { at < frame });
    match (next.checked_sub(1).and_then(|i| keys.get(i)), keys.get(next)) {
        (Some(&(from, a)), Some(&(to, b))) if to > from => a + (b - a) * ((frame - from) / (to - from)),
        (_, Some(&(_, value))) | (Some(&(_, value)), None) => value,
        (None, None) => 0.0,
    }
}

/// The part of `keys` from frame 0 to `period`.
fn crop(keys: &[(f32, f32)], period: f32) -> Keys {
    let mut out = Keys::new();
    push_key(&mut out, (0.0, sample(keys, 0.0, true)));
    for &key in keys.iter().filter(|(frame, _)| *frame > 0.0 && *frame < period) {
        push_key(&mut out, key);
    }
    push_key(&mut out, (period, sample(keys, period, false)));
    out
}

/// The track of `component` of the node `node` that plays `keys`, which cover no frame outside the period.
fn track(node: &str, component: u32, keys: &[(f32, f32)], period: f32) -> Result<Track> {
    const NAMES: [&str; 9] = ["tx", "ty", "tz", "rx", "ry", "rz", "sx", "sy", "sz"];
    let curve = format!("{node}.{}", NAMES.get(component as usize).copied().unwrap_or("visible"));
    let segments = keyed_segments(&curve, keys, period)?;
    Ok(Track { kind: "node", target: node.to_owned(), target_type: PLAIN_NODE_TARGET, component, curve, segments })
}

/// Seconds as whole frames.
fn frames(seconds: f32) -> f32 {
    (seconds * FRAMES_PER_SECOND).round()
}
