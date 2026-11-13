//! The facts the modern secondary physics (hair, dress, collider world) needs about an asset: which bones carry body
//! capsules, which meshes are room volumes, which mesh is the body skin, how thick the hair strands are and how a garment
//! behaves. They are data instead of names in the physics code.
//!
//! The base game's data is an embedded document (`base`) keyed by model name; a model that carries its own `PhysicsDef`
//! replaces the entry of its name wholesale (`effective`). `PhysicsDef::parse` reads the JSON schema of the design
//! (`extras.openosaka.physics`, documented in `docs/modding/Secondary-Physics.md`) with every number range-checked and every unknown key refused.
//!
//! Lengths are in world units, the units the constants below were measured in.
use std::{collections::HashMap, sync::LazyLock};

use serde_json::{Map, Value};

use crate::{ContentError, Result, model::ModelAsset};

/// The embedded base descriptor: today's tables of the modern physics, keyed by model name.
const BASE_JSON: &str = include_str!("physics_base.json");

/// Strands (guide pairs, drawn segments) of the actor's hair: the length of `HAIR_TOPOLOGY` in the scene's hair solver.
pub const HAIR_STRANDS: usize = 9;
/// Most body capsules a descriptor may hold: the collider world keeps 32 shapes per garment and the dress brings its own 6
/// helper colliders (`MAX_SHAPES` and `HELPER_COUNT` of `openosaka-scene`, which pins this number to them in a test).
pub const MAX_CAPSULES: usize = 26;
/// Most room volumes one model's descriptor may hold: one bit of a point's mask each (`MAX_VOLUMES` of `openosaka-scene`).
pub const MAX_VOLUMES: usize = 64;
/// Most cloth profiles one model's descriptor may hold: far more than a model has cloth materials.
pub const MAX_CLOTH_PROFILES: usize = 64;
/// Longest bone, mesh, geometry or material name (bytes) the descriptor accepts: hostile input must not allocate megabytes per name.
pub const MAX_NAME: usize = 256;
/// Most tags of a `meets` list: there are two tags, so a longer list repeats one.
const MAX_TAGS: usize = 2;

/// Which garments a body capsule is solid for (hair, dress), or which capsules a garment collides with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Meets(u8);

impl Meets {
    /// Nothing.
    pub const NONE: Self = Self(0);
    /// The hair.
    pub const HAIR: Self = Self(1);
    /// The dress (every cloth garment unless its profile says otherwise).
    pub const DRESS: Self = Self(2);

    /// Whether `self` and `other` share a tag.
    pub const fn has(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// The tags of both.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// A body capsule from the bone `from` to the bone `to`.
#[derive(Clone, Debug, PartialEq)]
pub struct CapsuleDef {
    /// Name of the bone at the first end.
    pub from: String,
    /// Name of the bone at the second end.
    pub to: String,
    /// Radius in units; `None` derives it at load from the skin of the actor: the 90th percentile of the distance of the vertices
    /// `from` carries the most to the segment, in the bind pose (a capsule whose bone carries too few vertices is skipped).
    pub radius: Option<f32>,
    /// Who collides with the capsule; `None` is the default, the dress ([`Meets::DRESS`]), and also lets a garment that is pinned
    /// inside the capsule leave it out of its colliders (a skirt hangs from the body it grows out of). A list is taken as written.
    pub meets: Option<Meets>,
    /// The garment's skin hold skips the body-mesh vertices that the two bones and every bone below them in the skeleton carry the
    /// most (an arm: hands and fingers cross a skirt).
    pub ignore_skin: bool,
}

/// How much of a mesh's bounds a volume keeps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cut {
    /// The whole bounding box.
    Whole,
    /// The upper `t` units under the top face (reaches below the box when the mesh is flatter than that).
    Top(f32),
}

/// A room volume: the box of the geometry named `geometry`, cut as `cut` says.
#[derive(Clone, Debug, PartialEq)]
pub struct VolumeDef {
    /// Name of the geometry of the mesh the volume stands for.
    pub geometry: String,
    /// How much of its bounds the volume keeps.
    pub cut: Cut,
}

/// The modern hair's own facts. The guide indices are the original's and stay in code.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HairDef {
    /// Half-width of each drawn strand in the order of the nine guide pairs of the hair: a strand's clearance from a surface.
    /// `None` derives them from the actor's skinned hair strip when the hair is built (the largest distance of a strip vertex a
    /// strand carries to its guide segment, the back strands times a share of it, see `openosaka-scene`'s `derive_strand_radii`).
    pub strand_radii: Option<[f32; HAIR_STRANDS]>,
}

/// Class of a garment: a preset that fills the other fields of its [`ClothProfile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// A skirt: today's modern dress.
    Skirt,
    /// A free garment (a ribbon): world gravity, no swing, no silhouette tether, no skin hold.
    Free,
}

/// Which force pulls a garment's loose points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gravity {
    /// The shared secondary force: the original's gravity plus the force the leg helpers write.
    Shared,
    /// The original's constant world gravity alone.
    World,
}

/// A garment as one damped oscillator in the frame of the body that carries it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swing {
    /// Natural frequency, radians per update.
    pub frequency: f32,
    /// Damping ratio.
    pub damping: f32,
    /// Share of the pinned points' motion the loose points ride in addition to the swing.
    pub carry: f32,
    /// How much more than the loose points are displaced the oscillator may hold (units).
    pub slack: f32,
    /// Largest motion of the pinned points per update that drives it (units).
    pub limit: f32,
    /// Powers of the horizontal share of the motion that drive it.
    pub sharpness: i32,
}

/// Holds the loose points within `distance` of the nearest body shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Silhouette {
    /// Farthest a loose point is allowed from the surface of the nearest body shape (units).
    pub distance: f32,
    /// Points at least this close to where the body carries them rigidly skip the search (units).
    pub rigid_near: f32,
}

/// Holds the garment outside the skinned body mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkinHold {
    /// How far outside the skin a point is held, on top of its clearance (units).
    pub offset: f32,
    /// How many links from the pins the garment takes to be pushed out of the skin in full.
    pub rows: f32,
    /// How much closer to the body than their contact distance the shapes let the points next to the pins (units).
    pub tightness: f32,
}

/// When a garment goes to sleep (its stages are skipped, its points kept).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sleep {
    /// Most the pinned points may move per update to count as at rest (units).
    pub motion: f32,
    /// Most the loose points may move per update on average to count as at rest (units).
    pub moved: f32,
    /// How far the pinned points may drift since it fell asleep before it wakes (units).
    pub drift: f32,
    /// Updates running at rest before it sleeps.
    pub after: u32,
    /// Offset (units) and speed (units per update) of the swing under which it counts as at rest.
    pub swing: [f32; 2],
}

/// How a cloth garment behaves in the modern physics. [`ClothProfile::skirt`] is today's dress to the last digit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClothProfile {
    /// The preset this profile started from.
    pub class: Class,
    /// Clearance the cloth keeps from a surface (the thickness of the drawn cloth, units).
    pub clearance: f32,
    /// Share of the tangential speed a sliding contact removes.
    pub friction: f32,
    /// Static friction: a contact whose tangential displacement is at most this multiple of its push sticks.
    pub stick: f32,
    /// Deepest a body shape may push a point in one substep (units).
    pub max_push: f32,
    /// Link passes per stage.
    pub passes: u32,
    /// Share of a link's stiffness when it is compressed.
    pub compression: f32,
    /// Share of its speed a point keeps from one stage to the next.
    pub retain: f32,
    /// The force on the loose points.
    pub gravity: Gravity,
    /// The oscillator of the garment as a whole; `None` leaves it to its links.
    pub swing: Option<Swing>,
    /// The tether to the body's silhouette; `None` for none.
    pub silhouette: Option<Silhouette>,
    /// The hold outside the body's skin; `None` for none.
    pub skin: Option<SkinHold>,
    /// When it sleeps.
    pub sleep: Sleep,
    /// The capsules it collides with.
    pub meets: Meets,
    /// Share of the pinned points' travel by which the body may push a dragged point deeper than `max_push`.
    pub drag: f32,
}

/// What the modern physics knows about one model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhysicsDef {
    /// Name of the mesh that is the body skin the dress is held outside of.
    pub body_mesh: Option<String>,
    /// Body capsules.
    pub capsules: Vec<CapsuleDef>,
    /// Room volumes.
    pub volumes: Vec<VolumeDef>,
    /// Profile of each cloth material, by material name; a cloth not listed here is a skirt.
    pub cloth: Vec<(String, ClothProfile)>,
    /// The hair's facts.
    pub hair: Option<HairDef>,
}

// The skirt preset: the numbers the modern dress was tuned with.

/// The modern dress keeps no speed from one stage to the next, like the original (a point squeezed between a link and a
/// surface must not trade speed with them: that shakes). Its inertia is the body's: see [`SKIRT_FREQUENCY`].
const SKIRT_RETAIN: f32 = 0.0;
/// Natural frequency of the skirt as a whole around the body that carries it, radians per update. The skirt is a damped
/// oscillator driven by the body: it lags a body walking at `v` units per update by `2 SKIRT_DAMPING v / SKIRT_FREQUENCY`
/// and swings back when the body stops. The links and the pins shorten what a point can lag, so the trail measured on the
/// dress is a share of that.
const SKIRT_FREQUENCY: f32 = 0.12;
/// How much more than the loose points are actually displaced the skirt's oscillator may hold (units).
const SKIRT_SLACK: f32 = 0.5;
/// Damping ratio of the skirt: 0.7 swings back past its rest by about 5% (one short swing at most; 0.5 would be 16%).
const SKIRT_DAMPING: f32 = 0.7;
/// The share of the pinned points' motion that the loose points ride in addition to the swing. The links (which fold) and the
/// pins alone let the skirt lag 9.3 units behind a walking body; riding half of its motion brings the trail to the original's
/// neighbourhood (7.6 units: the skirt stays a skirt, where 10 units left a flap with the legs showing). Steep: 0.55 gives
/// 5.4 units with a 35% overshoot.
const SKIRT_CARRY: f32 = 0.5;
/// How sharply the skirt's swing and carry follow only the level motion of the body: the horizontal share of the motion
/// squared this many times (2: a body sinking as fast as it moves back drives a quarter of it).
const SKIRT_SHARPNESS: i32 = 2;
/// How much deeper than [`SKIRT_MAX_PUSH`] the body may push a point it drags along, as a share of how far it carries the
/// pinned points in the update: a hip swinging into the cloth takes the points the links pull with it, which the fixed cap alone
/// left inside the body (measured on the chair, the walk and the turns). Half: one share higher and a squeezed pose (the
/// kotatsu) shakes when the clip moves the body.
const SKIRT_DRAG: f32 = 0.5;
/// Largest motion of the pinned points per update (units) that drives the skirt: twice a run (about 1 unit), so that a body
/// dropping onto a bed, or a smoothed glide of the presented body (up to 20 units in one update), cannot kick it harder.
const SKIRT_MOTION_LIMIT: f32 = 2.0;
/// Farthest a loose point of the dress is allowed from the surface of the nearest body shape (units): a skirt on a lying
/// girl is held beside her instead of falling out onto the mattress (40.8 u without it).
const SKIRT_SILHOUETTE: f32 = 10.0;
/// How many links from the pins the dress takes to be pushed out of the skin in full. The rows next to the pins already
/// stand where the animation puts the waist; the skin is a plane through the vertices around the point, and across the narrow
/// of the waist that plane lies out beyond the surface, so a push to it there stands the skirt off the body.
const SKIRT_SKIN_ROWS: f32 = 3.0;
/// Points at least this close to where the body carries them rigidly are near the body and skip the silhouette search (units).
const SKIRT_RIGID_NEAR: f32 = 18.0;
/// A dress goes to sleep (its stages are skipped, its points kept) once, for [`SKIRT_SLEEP_AFTER`] updates running, the body
/// and the room stood still, the pinned points moved at most this much (units), the skirt's swing was at rest and no point
/// moved more than [`SKIRT_SLEEP_MOVED`] (units, on average over the loose points: a few jittering points must not keep it
/// awake): a garment that has come to rest has nothing left to compute, and the contacts of a skirt pressed between a thigh
/// and a mattress cannot keep shaking it. It wakes when any of that stops, or when the pinned points have drifted
/// [`SKIRT_SLEEP_DRIFT`] since it fell asleep.
const SKIRT_SLEEP_MOTION: f32 = 0.05;
/// See [`SKIRT_SLEEP_MOTION`].
const SKIRT_SLEEP_MOVED: f32 = 0.02;
/// See [`SKIRT_SLEEP_MOTION`].
const SKIRT_SLEEP_DRIFT: f32 = 0.1;
/// See [`SKIRT_SLEEP_MOTION`].
const SKIRT_SLEEP_AFTER: u32 = 3;
/// The swing of a sleeping skirt: offset and speed under these (units, units per update).
const SKIRT_SLEEP_SWING: [f32; 2] = [0.3, 0.02];
/// Link passes per stage of the modern dress (the original runs one).
const SKIRT_PASSES: u32 = 1;
/// Share of a link's stiffness when it is compressed: cloth folds under its own weight instead of pushing back like a rod.
const SKIRT_COMPRESSION: f32 = 0.0;
/// Clearance the cloth keeps from a surface (the thickness of the drawn cloth).
const SKIRT_CLEARANCE: f32 = 0.05;
/// Share of the tangential speed a sliding dress contact removes (a garment rubs, it does not slide like ice).
const SKIRT_FRICTION: f32 = 0.5;
/// Static friction of the dress: a contact whose tangential displacement over the substep is at most this multiple of how
/// far the contact pushed the point sticks (it keeps no speed at all), so a point squeezed between a link and a surface
/// comes to rest instead of creeping.
const SKIRT_STICK: f32 = 4.0;
/// Deepest a body shape may push a point of the dress in one substep (units): a point deeper inside than a free point of the
/// dress travels in a substep is already behind the shape (the dress dragged across it by its links) and is left there, not
/// yanked across.
const SKIRT_MAX_PUSH: f32 = 1.5;
/// How much closer to the body the shapes let the points next to the pins of the dress than the points far from them (units,
/// off the shape's contact distance, tapering with the skin share to nothing). The shapes are fitted at the 90th percentile of
/// the skin, so they stand the first rows of the skirt off the waist (3.3 units off the skin against the original's 2.8);
/// the skin pass catches what goes through.
const SKIRT_TIGHTNESS: f32 = 1.0;
/// How far outside the skin of the body mesh a point of the dress is held, on top of its clearance (units): a thin cloth over
/// the skin, enough for the coarse mesh's chords.
const SKIRT_SKIN_OFFSET: f32 = 1.0;

const SKIRT_SWING: Swing = Swing {
    frequency: SKIRT_FREQUENCY,
    damping: SKIRT_DAMPING,
    carry: SKIRT_CARRY,
    slack: SKIRT_SLACK,
    limit: SKIRT_MOTION_LIMIT,
    sharpness: SKIRT_SHARPNESS,
};
const SKIRT_SILHOUETTE_HOLD: Silhouette = Silhouette { distance: SKIRT_SILHOUETTE, rigid_near: SKIRT_RIGID_NEAR };
const SKIRT_SKIN: SkinHold = SkinHold { offset: SKIRT_SKIN_OFFSET, rows: SKIRT_SKIN_ROWS, tightness: SKIRT_TIGHTNESS };

impl ClothProfile {
    /// Reads the `physics` block of a cloth material (spec 8.1): `class` picks the preset, every other field overrides it,
    /// every number is range-checked and an unknown key is an error naming it; `label` names the material in the errors.
    pub fn parse(value: &Value, label: &str) -> Result<Self> {
        parse_profile(value, label)
    }

    /// Today's modern dress.
    pub const fn skirt() -> Self {
        Self {
            class: Class::Skirt,
            clearance: SKIRT_CLEARANCE,
            friction: SKIRT_FRICTION,
            stick: SKIRT_STICK,
            max_push: SKIRT_MAX_PUSH,
            passes: SKIRT_PASSES,
            compression: SKIRT_COMPRESSION,
            retain: SKIRT_RETAIN,
            gravity: Gravity::Shared,
            swing: Some(SKIRT_SWING),
            silhouette: Some(SKIRT_SILHOUETTE_HOLD),
            skin: Some(SKIRT_SKIN),
            sleep: Sleep {
                motion: SKIRT_SLEEP_MOTION,
                moved: SKIRT_SLEEP_MOVED,
                drift: SKIRT_SLEEP_DRIFT,
                after: SKIRT_SLEEP_AFTER,
                swing: SKIRT_SLEEP_SWING,
            },
            meets: Meets::DRESS,
            drag: SKIRT_DRAG,
        }
    }

    /// A free garment (a ribbon): the skirt's contact and sleep numbers, world gravity, and no swing, tether or skin hold.
    pub const fn free() -> Self {
        Self { class: Class::Free, gravity: Gravity::World, swing: None, silhouette: None, skin: None, ..Self::skirt() }
    }
}

impl PhysicsDef {
    /// The profile of the cloth material `material`: its entry, or a skirt.
    pub fn profile(&self, material: &str) -> ClothProfile {
        self.cloth.iter().find(|(name, _)| name == material).map_or_else(ClothProfile::skirt, |(_, profile)| *profile)
    }

    /// Reads the schema of the design (documented in `docs/modding/Secondary-Physics.md`, aggregated per model): `body_mesh`, `capsules`, `volumes`, `cloth`
    /// (profiles by material name) and `hair`. Every number is range-checked and an unknown key is an error naming it;
    /// `label` names the document in the errors.
    pub fn parse(value: &Value, label: &str) -> Result<Self> {
        let map = object(value, label)?;
        only(map, &["body_mesh", "capsules", "volumes", "cloth", "hair"], label)?;
        let body_mesh = map.get("body_mesh").map(|v| string(v, label, "body_mesh")).transpose()?;
        let capsules = list(map, "capsules", label, MAX_CAPSULES)?
            .iter()
            .enumerate()
            .map(|(index, v)| parse_capsule(v, &format!("{label}: capsules[{index}]")))
            .collect::<Result<_>>()?;
        let volumes = list(map, "volumes", label, MAX_VOLUMES)?
            .iter()
            .enumerate()
            .map(|(index, v)| parse_volume(v, &format!("{label}: volumes[{index}]")))
            .collect::<Result<_>>()?;
        let cloth = match map.get("cloth") {
            None => Vec::new(),
            Some(v) => {
                let profiles = object(v, &format!("{label}: cloth"))?;
                if profiles.len() > MAX_CLOTH_PROFILES {
                    return fail(
                        label,
                        "cloth",
                        format!("holds {} profiles, at most {MAX_CLOTH_PROFILES}", profiles.len()),
                    );
                }
                profiles
                    .iter()
                    .map(|(name, v)| {
                        name_length(name, label, "cloth")?;
                        Ok((name.clone(), parse_profile(v, &format!("{label}: cloth {name}"))?))
                    })
                    .collect::<Result<_>>()?
            }
        };
        let hair = map.get("hair").map(|v| parse_hair(v, &format!("{label}: hair"))).transpose()?;
        Ok(Self { body_mesh, capsules, volumes, cloth, hair })
    }
}

/// What the `physics` of one glTF node says (spec 8.2): the node's own capsule, that its mesh is a room volume, that its mesh
/// is the body skin. [`decode_glb_model`](crate::model::decode_glb_model) assembles the nodes' and materials' blocks into the
/// model's [`PhysicsDef`].
#[derive(Clone, Debug, PartialEq)]
pub struct NodePhysics {
    /// A body capsule from this node (the bone) to the one named `to`.
    pub capsule: Option<NodeCapsule>,
    /// The box of this node's mesh is a room volume, cut this way.
    pub volume: Option<Cut>,
    /// This node's mesh is the body skin the dress is held outside of.
    pub body: bool,
}

/// The capsule of a node: the descriptor's [`CapsuleDef`] without its `from`, which is the node's own name.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeCapsule {
    /// Name of the bone at the second end.
    pub to: String,
    /// Radius in units; `None` derives it from the skin, see [`CapsuleDef::radius`].
    pub radius: Option<f32>,
    /// See [`CapsuleDef::meets`].
    pub meets: Option<Meets>,
    /// See [`CapsuleDef::ignore_skin`].
    pub ignore_skin: bool,
}

impl NodePhysics {
    /// Reads `{"capsule": {"to", "radius", "meets", "ignore_skin"}, "volume": .., "body": true}`; `volume` is `"whole"`,
    /// `{"top": units}` or `{"cut": "whole" | {"top": units}}` (spec 8.2 and 8.3 spell it both ways). Booleans may be `1`/`0`.
    /// Every number is range-checked and an unknown key is an error naming it; `label` names the node in the errors.
    pub fn parse(value: &Value, label: &str) -> Result<Self> {
        let map = object(value, label)?;
        only(map, &["capsule", "volume", "body"], label)?;
        let capsule = map.get("capsule").map(|v| parse_node_capsule(v, &format!("{label}: capsule"))).transpose()?;
        let volume = map.get("volume").map(|v| parse_node_volume(v, &format!("{label}: volume"))).transpose()?;
        let body = map.get("body").map_or(Ok(false), |v| flag(v, label, "body"))?;
        Ok(Self { capsule, volume, body })
    }
}

fn parse_node_capsule(value: &Value, label: &str) -> Result<NodeCapsule> {
    let map = object(value, label)?;
    only(map, &["to", "radius", "meets", "ignore_skin"], label)?;
    Ok(NodeCapsule {
        to: match map.get("to") {
            Some(value) => string(value, label, "to")?,
            None => return fail(label, "to", "is required"),
        },
        radius: map.get("radius").map(|v| number(v, CAPSULE_RADIUS, label, "radius").map(|r| r as f32)).transpose()?,
        meets: map.get("meets").map(|v| parse_meets(v, label)).transpose()?,
        ignore_skin: map.get("ignore_skin").map_or(Ok(false), |v| flag(v, label, "ignore_skin"))?,
    })
}

fn parse_node_volume(value: &Value, label: &str) -> Result<Cut> {
    match value {
        Value::Object(map) if map.contains_key("cut") => {
            only(map, &["cut"], label)?;
            parse_cut(&map["cut"], label)
        }
        Value::Object(_) | Value::String(_) => parse_cut(value, label),
        other => match flag(other, label, "volume") {
            Ok(true) => Ok(Cut::Whole),
            _ => fail(label, "volume", "must be \"whole\", {\"top\": units}, {\"cut\": ..} or true"),
        },
    }
}

/// Most vertices a cloth geometry may have: every one may be a loose point of the dress. About nine times the largest base
/// garment (437 vertices, `ETONADRESS`, measured on the imported content) and far under the 65 535 the collider world's `u16`
/// point indices address.
pub const MAX_LOOSE_POINTS: usize = 4096;

impl PhysicsDef {
    /// Checks the descriptor `self` of `model` against it: counts within the `MAX_*` bounds, finite numbers, and every name it
    /// refers to present (a capsule's bones among the model's nodes and transforms, a volume's geometry, the body mesh, a
    /// cloth profile's material with a `cloth`). Errors name the model and the element.
    pub fn validate(&self, model: &ModelAsset) -> Result<()> {
        let name = &model.name;
        let bad = |what: String| Err(ContentError::Contract(format!("{name}: physics: {what}")));
        for (count, max, what) in [
            (self.capsules.len(), MAX_CAPSULES, "capsules"),
            (self.volumes.len(), MAX_VOLUMES, "volumes"),
            (self.cloth.len(), MAX_CLOTH_PROFILES, "cloth profiles"),
        ] {
            if count > max {
                return bad(format!("{count} {what}, at most {max}"));
            }
        }
        let long = self
            .capsules
            .iter()
            .flat_map(|capsule| [&capsule.from, &capsule.to])
            .chain(self.volumes.iter().map(|volume| &volume.geometry))
            .chain(&self.body_mesh)
            .chain(self.cloth.iter().map(|(material, _)| material))
            .find(|name| name.len() > MAX_NAME);
        if let Some(name) = long {
            return bad(format!("a name of {} bytes, at most {MAX_NAME}", name.len()));
        }
        let bone =
            |bone: &str| model.transforms.iter().any(|t| t.name == bone) || model.nodes.iter().any(|n| n.name == bone);
        for capsule in &self.capsules {
            for end in [&capsule.from, &capsule.to] {
                if !bone(end) {
                    return bad(format!(
                        "capsule {}->{}: `{end}` is not a node of the model",
                        capsule.from, capsule.to
                    ));
                }
            }
            if capsule.radius.is_some_and(|radius| !radius.is_finite() || radius <= 0.0) {
                return bad(format!("capsule {}->{}: radius is not a positive number", capsule.from, capsule.to));
            }
        }
        for volume in &self.volumes {
            if !model.geometries.iter().any(|geometry| geometry.name == volume.geometry) {
                return bad(format!("volume `{}`: the model has no such geometry", volume.geometry));
            }
            if matches!(volume.cut, Cut::Top(top) if !top.is_finite() || top <= 0.0) {
                return bad(format!("volume `{}`: the top cut is not a positive length", volume.geometry));
            }
        }
        if let Some(mesh) = &self.body_mesh
            && !model.meshes.iter().any(|candidate| &candidate.name == mesh)
        {
            return bad(format!("body mesh `{mesh}`: the model has no such mesh"));
        }
        for (material, _) in &self.cloth {
            if !model.materials.iter().any(|candidate| &candidate.name == material && candidate.cloth.is_some()) {
                return bad(format!("cloth profile `{material}`: the model has no cloth material of that name"));
            }
        }
        if let Some(radii) = self.hair.and_then(|hair| hair.strand_radii)
            && radii.iter().any(|radius| !radius.is_finite() || *radius < 0.0)
        {
            return bad("hair strand radii are not finite lengths".into());
        }
        Ok(())
    }
}

/// The embedded base descriptor, parsed once.
static BASE: LazyLock<HashMap<String, PhysicsDef>> = LazyLock::new(|| {
    #[expect(
        clippy::expect_used,
        reason = "the embedded descriptor is a compile-time constant that the_base_descriptor_transcribes_the_old_tables parses"
    )]
    let map = parse_base().expect("physics_base.json is a valid descriptor");
    map
});

fn parse_base() -> Result<HashMap<String, PhysicsDef>> {
    let document: Value = serde_json::from_str(BASE_JSON)
        .map_err(|error| ContentError::Format(format!("physics_base.json: invalid JSON: {error}")))?;
    object(&document, "physics_base.json")?
        .iter()
        .map(|(model, value)| Ok((model.clone(), PhysicsDef::parse(value, &format!("physics_base.json: {model}"))?)))
        .collect()
}

static NOTHING: PhysicsDef =
    PhysicsDef { body_mesh: None, capsules: Vec::new(), volumes: Vec::new(), cloth: Vec::new(), hair: None };

/// The base game's descriptor of the model named `model` (the embedded document), if it has one.
pub fn base(model: &str) -> Option<&'static PhysicsDef> {
    BASE.get(model)
}

/// What the physics reads for `model`: its own data when it carries any (`Some`, even an empty one: it replaces the embedded
/// entry wholesale, so a mod model with other node names never resolves against base names), else the base entry of its
/// name, else nothing.
pub fn effective(model: &ModelAsset) -> &PhysicsDef {
    model.physics.as_ref().or_else(|| base(&model.name)).unwrap_or(&NOTHING)
}

// Ranges of the schema. The first group's are documented in `docs/modding/Secondary-Physics.md`; the sub-objects' are chosen to hold the
// skirt's numbers with room and to keep every divisor and exponent sane.

/// An inclusive range of a number, in the units of the field.
type Range = (f64, f64);

/// Radius of a body capsule (units): the fitted radii are 3.7 to 11.3.
const CAPSULE_RADIUS: Range = (0.01, 100.0);
/// How much of a volume's top a `top` cut keeps (units): the floor keeps 10.
const CUT_TOP: Range = (0.01, 100.0);
/// Half-width of a hair strand (units): the fitted ones are 0.96 to 5.58.
const STRAND_RADIUS: Range = (0.0, 32.0);
/// Spec 8.1.
const CLEARANCE: Range = (0.0, 2.0);
/// Spec 8.1.
const FRICTION: Range = (0.0, 1.0);
/// Spec 8.1.
const STICK: Range = (0.0, 16.0);
/// Spec 8.1.
const MAX_PUSH: Range = (0.1, 16.0);
/// Spec 8.1.
const DRAG: Range = (0.0, 2.0);
/// Spec 8.1.
const PASSES: Range = (1.0, 4.0);
/// Spec 8.1.
const SHARE: Range = (0.0, 1.0);
/// Natural frequency of the swing (radians per update).
const SWING_FREQUENCY: Range = (0.0, 1.0);
/// Damping ratio of the swing.
const SWING_DAMPING: Range = (0.0, 4.0);
/// Lengths of the swing and the silhouette (units).
const LENGTH: Range = (0.0, 1000.0);
/// Powers of the horizontal share of the swing's drive.
const SHARPNESS: Range = (0.0, 8.0);
/// Rows of the skin hold: a divisor, so at least one.
const SKIN_ROWS: Range = (1.0, 16.0);
/// Tightness of the skin hold (units).
const SKIN_TIGHTNESS: Range = (0.0, 16.0);
/// Offset of the skin hold (units).
const SKIN_OFFSET: Range = (0.0, 16.0);
/// Per-update motions and drifts of the sleep rule (units).
const SLEEP_MOVE: Range = (0.0, 16.0);
/// Updates at rest before sleeping.
const SLEEP_AFTER: Range = (0.0, 1000.0);

fn fail<T>(label: &str, key: &str, why: impl std::fmt::Display) -> Result<T> {
    Err(ContentError::Contract(format!("{label}: `{key}` {why}")))
}

fn object<'a>(value: &'a Value, label: &str) -> Result<&'a Map<String, Value>> {
    value.as_object().ok_or_else(|| ContentError::Contract(format!("{label}: must be an object")))
}

/// Refuses a key of `map` outside `allowed`, naming it.
fn only(map: &Map<String, Value>, allowed: &[&str], label: &str) -> Result<()> {
    match map.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(key) => fail(label, key, format!("is not a key of this block (allowed: {})", allowed.join(", "))),
        None => Ok(()),
    }
}

fn name_length(text: &str, label: &str, key: &str) -> Result<()> {
    if text.len() > MAX_NAME {
        return fail(label, key, format!("is {} bytes long, at most {MAX_NAME}", text.len()));
    }
    Ok(())
}

fn string(value: &Value, label: &str, key: &str) -> Result<String> {
    match value.as_str() {
        Some(text) if !text.is_empty() => name_length(text, label, key).map(|()| text.to_owned()),
        _ => fail(label, key, "must be a non-empty string"),
    }
}

/// The list at `key` (empty when absent) of at most `max` entries: counted before anything is built from it.
fn list<'a>(map: &'a Map<String, Value>, key: &str, label: &str, max: usize) -> Result<&'a [Value]> {
    let Some(value) = map.get(key) else { return Ok(&[]) };
    let Some(entries) = value.as_array() else {
        return Err(ContentError::Contract(format!("{label}: `{key}` must be a list")));
    };
    if entries.len() > max {
        return fail(label, key, format!("holds {} entries, at most {max}", entries.len()));
    }
    Ok(entries)
}

/// A finite number within `range`.
fn number(value: &Value, range: Range, label: &str, key: &str) -> Result<f64> {
    let Some(number) = value.as_f64().filter(|number| number.is_finite()) else {
        return fail(label, key, "must be a finite number");
    };
    if number < range.0 || number > range.1 {
        return fail(label, key, format!("is {number}, outside {}..{}", range.0, range.1));
    }
    Ok(number)
}

/// The number at `key` within `range`, or `default` when absent.
fn field(map: &Map<String, Value>, key: &str, range: Range, default: f32, label: &str) -> Result<f32> {
    map.get(key).map_or(Ok(default), |value| number(value, range, label, key).map(|number| number as f32))
}

/// The whole number at `key` within `range`, or `default` when absent.
fn count(map: &Map<String, Value>, key: &str, range: Range, default: u32, label: &str) -> Result<u32> {
    let Some(value) = map.get(key) else { return Ok(default) };
    let number = number(value, range, label, key)?;
    if number.fract() != 0.0 {
        return fail(label, key, "must be a whole number");
    }
    Ok(number as u32)
}

/// A boolean as `true`/`false` or `1`/`0` (what Blender may export).
fn flag(value: &Value, label: &str, key: &str) -> Result<bool> {
    match (value.as_bool(), value.as_i64()) {
        (Some(flag), _) => Ok(flag),
        (None, Some(0)) => Ok(false),
        (None, Some(1)) => Ok(true),
        _ => fail(label, key, "must be true, false, 1 or 0"),
    }
}

fn parse_meets(value: &Value, label: &str) -> Result<Meets> {
    let Some(tags) = value.as_array().filter(|tags| tags.len() <= MAX_TAGS) else {
        return fail(label, "meets", format!("must be a list of at most {MAX_TAGS} tags, \"hair\" and \"dress\""));
    };
    tags.iter().try_fold(Meets::NONE, |meets, tag| match tag.as_str() {
        Some("hair") => Ok(meets.union(Meets::HAIR)),
        Some("dress") => Ok(meets.union(Meets::DRESS)),
        _ => fail(label, "meets", "holds a tag other than \"hair\" and \"dress\""),
    })
}

fn parse_capsule(value: &Value, label: &str) -> Result<CapsuleDef> {
    let map = object(value, label)?;
    only(map, &["from", "to", "radius", "meets", "ignore_skin"], label)?;
    let name = |key: &str| match map.get(key) {
        Some(value) => string(value, label, key),
        None => fail(label, key, "is required"),
    };
    Ok(CapsuleDef {
        from: name("from")?,
        to: name("to")?,
        radius: map.get("radius").map(|v| number(v, CAPSULE_RADIUS, label, "radius").map(|r| r as f32)).transpose()?,
        meets: map.get("meets").map(|v| parse_meets(v, label)).transpose()?,
        ignore_skin: map.get("ignore_skin").map_or(Ok(false), |v| flag(v, label, "ignore_skin"))?,
    })
}

fn parse_volume(value: &Value, label: &str) -> Result<VolumeDef> {
    let map = object(value, label)?;
    only(map, &["geometry", "cut"], label)?;
    let geometry = match map.get("geometry") {
        Some(value) => string(value, label, "geometry")?,
        None => return fail(label, "geometry", "is required"),
    };
    let cut = map.get("cut").map_or(Ok(Cut::Whole), |value| parse_cut(value, label))?;
    Ok(VolumeDef { geometry, cut })
}

/// `"whole"` or `{"top": units}`.
fn parse_cut(value: &Value, label: &str) -> Result<Cut> {
    match value {
        Value::String(text) if text == "whole" => Ok(Cut::Whole),
        Value::Object(top) => {
            only(top, &["top"], label)?;
            match top.get("top") {
                Some(value) => Ok(Cut::Top(number(value, CUT_TOP, label, "cut.top")? as f32)),
                None => fail(label, "cut", "needs `top`"),
            }
        }
        _ => fail(label, "cut", "must be \"whole\" or {\"top\": units}"),
    }
}

fn parse_hair(value: &Value, label: &str) -> Result<HairDef> {
    let map = object(value, label)?;
    only(map, &["strand_radii"], label)?;
    if !map.contains_key("strand_radii") {
        return Ok(HairDef::default());
    }
    let radii = list(map, "strand_radii", label, HAIR_STRANDS)?;
    if radii.len() != HAIR_STRANDS {
        return fail(label, "strand_radii", format!("holds {} numbers, not {HAIR_STRANDS}", radii.len()));
    }
    let mut strand_radii = [0.0; HAIR_STRANDS];
    for (slot, value) in strand_radii.iter_mut().zip(radii) {
        *slot = number(value, STRAND_RADIUS, label, "strand_radii")? as f32;
    }
    Ok(HairDef { strand_radii: Some(strand_radii) })
}

fn parse_profile(value: &Value, label: &str) -> Result<ClothProfile> {
    let map = object(value, label)?;
    only(
        map,
        &[
            "class",
            "meets",
            "clearance",
            "friction",
            "stick",
            "max_push",
            "drag",
            "passes",
            "compression",
            "retain",
            "gravity",
            "swing",
            "silhouette",
            "skin",
            "sleep",
        ],
        label,
    )?;
    let preset = match map.get("class").map(Value::as_str) {
        None | Some(Some("skirt")) => ClothProfile::skirt(),
        Some(Some("free")) => ClothProfile::free(),
        Some(_) => return fail(label, "class", "must be \"skirt\" or \"free\""),
    };
    let gravity = match map.get("gravity").map(Value::as_str) {
        None => preset.gravity,
        Some(Some("shared")) => Gravity::Shared,
        Some(Some("world")) => Gravity::World,
        Some(_) => return fail(label, "gravity", "must be \"shared\" or \"world\""),
    };
    Ok(ClothProfile {
        class: preset.class,
        clearance: field(map, "clearance", CLEARANCE, preset.clearance, label)?,
        friction: field(map, "friction", FRICTION, preset.friction, label)?,
        stick: field(map, "stick", STICK, preset.stick, label)?,
        max_push: field(map, "max_push", MAX_PUSH, preset.max_push, label)?,
        passes: count(map, "passes", PASSES, preset.passes, label)?,
        compression: field(map, "compression", SHARE, preset.compression, label)?,
        retain: field(map, "retain", SHARE, preset.retain, label)?,
        gravity,
        swing: optional(map, "swing", preset.swing.unwrap_or(SKIRT_SWING), preset.swing, label, parse_swing)?,
        silhouette: optional(
            map,
            "silhouette",
            preset.silhouette.unwrap_or(SKIRT_SILHOUETTE_HOLD),
            preset.silhouette,
            label,
            parse_silhouette,
        )?,
        skin: optional(map, "skin", preset.skin.unwrap_or(SKIRT_SKIN), preset.skin, label, parse_skin)?,
        sleep: map.get("sleep").map_or(Ok(preset.sleep), |v| parse_sleep(v, preset.sleep, label))?,
        meets: map.get("meets").map_or(Ok(preset.meets), |v| parse_meets(v, label))?,
        drag: field(map, "drag", DRAG, preset.drag, label)?,
    })
}

/// An optional block: absent keeps `preset`, `null` is `None`, an object overrides `base` field by field.
fn optional<T>(
    map: &Map<String, Value>,
    key: &str,
    base: T,
    preset: Option<T>,
    label: &str,
    parse: fn(&Value, T, &str) -> Result<T>,
) -> Result<Option<T>> {
    match map.get(key) {
        None => Ok(preset),
        Some(Value::Null) => Ok(None),
        Some(value) => parse(value, base, &format!("{label}: {key}")).map(Some),
    }
}

fn parse_swing(value: &Value, base: Swing, label: &str) -> Result<Swing> {
    let map = object(value, label)?;
    only(map, &["frequency", "damping", "carry", "slack", "limit", "sharpness"], label)?;
    Ok(Swing {
        frequency: field(map, "frequency", SWING_FREQUENCY, base.frequency, label)?,
        damping: field(map, "damping", SWING_DAMPING, base.damping, label)?,
        carry: field(map, "carry", SHARE, base.carry, label)?,
        slack: field(map, "slack", LENGTH, base.slack, label)?,
        limit: field(map, "limit", LENGTH, base.limit, label)?,
        sharpness: count(map, "sharpness", SHARPNESS, base.sharpness as u32, label)? as i32,
    })
}

/// A silhouette is a length (the `distance`) or an object of both fields.
fn parse_silhouette(value: &Value, base: Silhouette, label: &str) -> Result<Silhouette> {
    if value.is_number() {
        return Ok(Silhouette { distance: number(value, LENGTH, label, "silhouette")? as f32, ..base });
    }
    let map = object(value, label)?;
    only(map, &["distance", "rigid_near"], label)?;
    Ok(Silhouette {
        distance: field(map, "distance", LENGTH, base.distance, label)?,
        rigid_near: field(map, "rigid_near", LENGTH, base.rigid_near, label)?,
    })
}

fn parse_skin(value: &Value, base: SkinHold, label: &str) -> Result<SkinHold> {
    let map = object(value, label)?;
    only(map, &["offset", "rows", "tightness"], label)?;
    Ok(SkinHold {
        offset: field(map, "offset", SKIN_OFFSET, base.offset, label)?,
        rows: field(map, "rows", SKIN_ROWS, base.rows, label)?,
        tightness: field(map, "tightness", SKIN_TIGHTNESS, base.tightness, label)?,
    })
}

fn parse_sleep(value: &Value, base: Sleep, label: &str) -> Result<Sleep> {
    let label = &format!("{label}: sleep");
    let map = object(value, label)?;
    only(map, &["motion", "moved", "drift", "after", "swing"], label)?;
    let swing = match map.get("swing") {
        None => base.swing,
        Some(value) => match value.as_array().map(Vec::as_slice) {
            Some([offset, speed]) => {
                [number(offset, SLEEP_MOVE, label, "swing")? as f32, number(speed, SLEEP_MOVE, label, "swing")? as f32]
            }
            _ => return fail(label, "swing", "must be [offset, speed]"),
        },
    };
    Ok(Sleep {
        motion: field(map, "motion", SLEEP_MOVE, base.motion, label)?,
        moved: field(map, "moved", SLEEP_MOVE, base.moved, label)?,
        drift: field(map, "drift", SLEEP_MOVE, base.drift, label)?,
        after: count(map, "after", SLEEP_AFTER, base.after, label)?,
        swing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TransformNode;

    fn capsule(from: &str, to: &str, radius: Option<f32>, hair: bool, dress: bool, arm: bool) -> CapsuleDef {
        let meets = Some(match (hair, dress) {
            (true, true) => Meets::HAIR.union(Meets::DRESS),
            (true, false) => Meets::HAIR,
            (false, true) => Meets::DRESS,
            (false, false) => Meets::NONE,
        });
        CapsuleDef { from: from.into(), to: to.into(), radius, meets, ignore_skin: arm }
    }

    fn volume(geometry: &str, cut: Cut) -> VolumeDef {
        VolumeDef { geometry: geometry.into(), cut }
    }

    fn model(name: &str, physics: Option<PhysicsDef>) -> ModelAsset {
        ModelAsset {
            name: name.into(),
            nodes: Vec::new(),
            transforms: Vec::new(),
            materials: Vec::new(),
            geometries: Vec::new(),
            meshes: Vec::new(),
            roots: Vec::new(),
            textures: Vec::new(),
            physics,
        }
    }

    /// The tables as they were before the descriptor (`BODY_SHAPES`, `ROOM_VOLUMES`, `STRAND_RADII` and
    /// the `DRESS_*` constants), copied here as literals.
    #[test]
    fn the_base_descriptor_transcribes_the_old_tables() {
        // `body(from, to, radius, hair, dress)` and `arm(from, to, radius, hair)` rows of `BODY_SHAPES`. The radii that the
        // derivation from the skin matches (`derived_capsule_radii_match_the_base_descriptor` in `openosaka-scene`) are
        // gone: `None`. The other three keep the table's, outside the 0.35 tolerance of the derivation (the plain 90th percentile).
        let capsules = vec![
            capsule("sholderL1", "udeL1", None, true, false, true),
            capsule("udeL1", "udeL2", None, true, false, true),
            capsule("udeL2", "teL", None, false, false, true),
            capsule("teL", "yubiL2", Some(5.5), false, false, true),
            capsule("sholderR1", "udeR1", None, true, false, true),
            capsule("udeR1", "udeR2", None, true, false, true),
            capsule("udeR2", "teR", None, false, false, true),
            capsule("teR", "yubiR2", Some(5.5), false, false, true),
            capsule("koshi", "spine1", Some(9.4), true, false, false),
            capsule("spine1", "spine2", None, true, true, false),
            capsule("spine2", "neck", None, true, true, false),
            capsule("LegL2", "ashiL1", None, false, true, false),
            capsule("LegR2", "ashiR1", None, false, true, false),
            capsule("ashiL1", "ashiL2", None, false, true, false),
            capsule("ashiR1", "ashiR2", None, false, true, false),
        ];
        let osaka = base("OSAKA").expect("the base describes OSAKA");
        assert_eq!(osaka.capsules, capsules);
        assert_eq!(osaka.body_mesh.as_deref(), Some("osaka2003EShape"));
        assert_eq!(osaka.hair, None, "the strand radii are derived from the hair strip now");
        // `ROOM_VOLUMES` (`FLOOR_DEPTH` 10, `DESK_TOP` 8, `SEAT_TOP` 6).
        let room = [
            volume("roomShape_003", Cut::Top(10.0)),
            volume("deskShape2003_035", Cut::Top(8.0)),
            volume("Bed2003CVCShape_029", Cut::Whole),
            volume("Bed2003CVCShape_030", Cut::Whole),
            volume("Bed2003CVCShape_031", Cut::Whole),
        ];
        assert_eq!(base("ROOM").expect("ROOM").volumes, room);
        assert_eq!(base("KOTATSU").expect("KOTATSU").volumes, [volume("kotatsuBodyShape_004", Cut::Whole)]);
        assert_eq!(base("CHAIR").expect("CHAIR").volumes, [volume("chairShape_000", Cut::Top(6.0))]);
        // The skirt: `DRESS_*`, `WAIST_TIGHTNESS`, `DRESS_FRICTION`, `DRESS_STICK`, `MAX_DRESS_PUSH`, `BODY_SKIN_OFFSET`.
        let skirt = ClothProfile::skirt();
        assert_eq!(
            (skirt.clearance, skirt.friction, skirt.stick, skirt.max_push, skirt.drag, skirt.passes),
            (0.05, 0.5, 4.0, 1.5, 0.5, 1)
        );
        assert_eq!(
            (skirt.compression, skirt.retain, skirt.gravity, skirt.meets),
            (0.0, 0.0, Gravity::Shared, Meets::DRESS)
        );
        assert_eq!(
            skirt.swing,
            Some(Swing { frequency: 0.12, damping: 0.7, carry: 0.5, slack: 0.5, limit: 2.0, sharpness: 2 })
        );
        assert_eq!(skirt.silhouette, Some(Silhouette { distance: 10.0, rigid_near: 18.0 }));
        assert_eq!(skirt.skin, Some(SkinHold { offset: 1.0, rows: 3.0, tightness: 1.0 }));
        assert_eq!(skirt.sleep, Sleep { motion: 0.05, moved: 0.02, drift: 0.1, after: 3, swing: [0.3, 0.02] });
        // The document says the same through the parser, and a free garment differs where the spec says.
        let parsed = parse_profile(&serde_json::json!({"class": "skirt"}), "test").expect("skirt");
        assert_eq!(parsed, skirt);
        let free = parse_profile(&serde_json::json!({"class": "free"}), "test").expect("free");
        assert_eq!((free.gravity, free.swing, free.silhouette, free.skin), (Gravity::World, None, None, None));
        assert_eq!(free, ClothProfile::free());
    }

    #[test]
    fn parse_refuses_unknown_keys_and_out_of_range_values() {
        let cloth = |profile: Value| PhysicsDef::parse(&serde_json::json!({"cloth": {"M": profile}}), "test");
        let refused = |result: Result<PhysicsDef>, key: &str| {
            let message = result.expect_err("refused").to_string();
            assert!(message.contains(key), "the error names `{key}`: {message}");
        };
        refused(cloth(serde_json::json!({"clearance": 5})), "clearance");
        refused(cloth(serde_json::json!({"bogus": 1})), "bogus");
        refused(cloth(serde_json::json!({"clearance": null})), "clearance");
        refused(cloth(serde_json::json!({"friction": "nan"})), "friction");
        refused(cloth(serde_json::json!({"class": "x"})), "class");
        refused(cloth(serde_json::json!({"passes": 1.5})), "passes");
        refused(cloth(serde_json::json!({"swing": {"wobble": 1}})), "wobble");
        refused(cloth(serde_json::json!({"skin": {"rows": 0}})), "rows");
        refused(PhysicsDef::parse(&serde_json::json!({"capsules": [{"from": "a"}]}), "test"), "to");
        refused(
            PhysicsDef::parse(&serde_json::json!({"capsules": [{"from": "a", "to": "b", "meets": ["x"]}]}), "t"),
            "meets",
        );
        refused(PhysicsDef::parse(&serde_json::json!({"volumes": [{"geometry": "g", "cut": "half"}]}), "t"), "cut");
        refused(PhysicsDef::parse(&serde_json::json!({"hair": {"strand_radii": [1.0]}}), "t"), "strand_radii");
        refused(PhysicsDef::parse(&serde_json::json!({"physics": {}}), "t"), "physics");
        // The edges of a range are inside it, and a Blender-shaped 1/0 boolean is a boolean.
        let edge =
            cloth(serde_json::json!({"clearance": 2, "max_push": 0.1, "passes": 4, "swing": null})).expect("edges");
        assert_eq!(edge.cloth[0].1.swing, None);
        let capsule =
            PhysicsDef::parse(&serde_json::json!({"capsules": [{"from": "a", "to": "b", "ignore_skin": 1}]}), "t")
                .expect("capsule");
        assert_eq!(capsule.capsules[0].meets, None, "the default: the dress, and the pins' derivation");
        assert!(capsule.capsules[0].ignore_skin && capsule.capsules[0].radius.is_none());
    }

    #[test]
    fn parse_bounds_what_a_hostile_descriptor_may_hold() {
        let capsule = serde_json::json!({"from": "a", "to": "b"});
        let refused = |value: Value, key: &str| {
            let message = PhysicsDef::parse(&value, "t").expect_err("refused").to_string();
            assert!(message.contains(key), "the error names `{key}`: {message}");
        };
        let full = serde_json::json!({"capsules": vec![capsule.clone(); MAX_CAPSULES]});
        assert_eq!(PhysicsDef::parse(&full, "t").expect("at the cap").capsules.len(), MAX_CAPSULES);
        refused(serde_json::json!({"capsules": vec![capsule; MAX_CAPSULES + 1]}), "capsules");
        refused(serde_json::json!({"volumes": vec![serde_json::json!({"geometry": "g"}); MAX_VOLUMES + 1]}), "volumes");
        let profiles: Map<String, Value> =
            (0..=MAX_CLOTH_PROFILES).map(|n| (n.to_string(), serde_json::json!({}))).collect();
        refused(serde_json::json!({ "cloth": profiles }), "cloth");
        refused(serde_json::json!({"body_mesh": "x".repeat(MAX_NAME + 1)}), "body_mesh");
        refused(
            serde_json::json!({"capsules": [{"from": "a", "to": "b", "meets": vec!["hair"; MAX_TAGS + 1]}]}),
            "meets",
        );
        refused(serde_json::json!({"hair": {"strand_radii": vec![1.0; 3]}}), "strand_radii");
        let nine = PhysicsDef::parse(&serde_json::json!({"hair": {"strand_radii": vec![1.0; HAIR_STRANDS]}}), "t");
        assert_eq!(nine.expect("nine radii").hair, Some(HairDef { strand_radii: Some([1.0; HAIR_STRANDS]) }));
    }

    #[test]
    fn a_model_with_its_own_physics_replaces_the_embedded_entry() {
        let own = PhysicsDef { volumes: vec![volume("mine", Cut::Whole)], ..PhysicsDef::default() };
        assert_eq!(effective(&model("ROOM", Some(own.clone()))).volumes, own.volumes, "its own, not the base ROOM's");
        assert_eq!(effective(&model("ROOM", None)), base("ROOM").expect("ROOM"), "no data: the base's");
        assert_eq!(
            effective(&model("ROOM", Some(PhysicsDef::default()))),
            &PhysicsDef::default(),
            "an explicit empty descriptor is an override: the room loses its volumes"
        );
        assert_eq!(effective(&model("SOMETHINGELSE", None)), &PhysicsDef::default(), "no base entry: nothing");
    }

    #[test]
    fn a_mod_actor_without_hair_data_has_no_radii_and_derives_them() {
        let capsules_only = PhysicsDef { body_mesh: Some("mine".into()), ..PhysicsDef::default() };
        assert_eq!(effective(&model("OSAKA", Some(capsules_only))).hair, None, "its descriptor replaces the base's");
        let own = HairDef { strand_radii: Some([1.0; HAIR_STRANDS]) };
        let with_hair = PhysicsDef { hair: Some(own), ..PhysicsDef::default() };
        assert_eq!(effective(&model("OSAKA", Some(with_hair))).hair, Some(own), "its own wins when it has one");
        let parsed = PhysicsDef::parse(&serde_json::json!({"hair": {}}), "t").expect("an empty hair block");
        assert_eq!(parsed.hair, Some(HairDef::default()), "no radii: derive");
    }

    #[test]
    fn a_node_block_reads_both_volume_spellings_and_integer_booleans() {
        let parse = |text: &str| NodePhysics::parse(&serde_json::from_str(text).expect("json"), "node `Seat`");
        let spelled = |text: &str| parse(text).expect(text).volume;
        assert_eq!(spelled(r#"{"volume": "whole"}"#), Some(Cut::Whole));
        assert_eq!(spelled(r#"{"volume": {"top": 6}}"#), Some(Cut::Top(6.0)));
        assert_eq!(spelled(r#"{"volume": {"cut": {"top": 6}}}"#), Some(Cut::Top(6.0)));
        assert_eq!(spelled(r#"{"volume": {"cut": "whole"}}"#), Some(Cut::Whole));
        let block = parse(r#"{"body": 1, "capsule": {"to": "b", "radius": 2, "ignore_skin": 1, "meets": ["hair"]}}"#)
            .expect("integer booleans");
        let capsule = block.capsule.expect("capsule");
        assert!(block.body && capsule.ignore_skin);
        assert_eq!((capsule.to.as_str(), capsule.radius, capsule.meets), ("b", Some(2.0), Some(Meets::HAIR)));
        assert!(!parse(r#"{"body": 0}"#).expect("zero").body);
        for hostile in [
            r#"{"body": 2}"#,
            r#"{"body": "yes"}"#,
            r#"{"volume": {"top": -1}}"#,
            r#"{"volume": {"top": 1e30}}"#,
            r#"{"capsule": {"to": "b", "radius": 0}}"#,
            r#"{"capsule": {"radius": 1}}"#,
            r#"{"capsule": {"to": "b", "extra": 1}}"#,
            r#"{"unknown": 1}"#,
            r#"[]"#,
        ] {
            let message = parse(hostile).expect_err(hostile).to_string();
            assert!(message.contains("node `Seat`"), "{hostile}: {message}");
        }
    }

    #[test]
    fn validation_names_what_the_model_lacks() {
        let mut asset = model("PROP", None);
        for name in ["Hip", "Knee"] {
            asset.transforms.push(TransformNode {
                name: name.into(),
                attribute: 1,
                scalars: [0.0; 9],
                bind_tail: None,
            });
        }
        let physics = |capsule: CapsuleDef| PhysicsDef { capsules: vec![capsule], ..PhysicsDef::default() };
        assert!(physics(capsule("Hip", "Knee", Some(2.0), false, true, false)).validate(&asset).is_ok());
        let missing =
            physics(capsule("Hip", "Ankle", Some(2.0), false, true, false)).validate(&asset).expect_err("no Ankle");
        assert!(missing.to_string().contains("PROP") && missing.to_string().contains("Ankle"), "{missing}");
        let volume = PhysicsDef { volumes: vec![volume("nothing_000", Cut::Whole)], ..PhysicsDef::default() };
        assert!(volume.validate(&asset).expect_err("no geometry").to_string().contains("nothing_000"));
        let body = PhysicsDef { body_mesh: Some("Skin".into()), ..PhysicsDef::default() };
        assert!(body.validate(&asset).expect_err("no mesh").to_string().contains("Skin"));
        let many = PhysicsDef {
            capsules: vec![capsule("Hip", "Knee", Some(2.0), false, true, false); MAX_CAPSULES + 1],
            ..PhysicsDef::default()
        };
        let message = many.validate(&asset).expect_err("too many").to_string();
        assert!(message.contains("capsules") && message.contains("at most"), "{message}");
    }
}
