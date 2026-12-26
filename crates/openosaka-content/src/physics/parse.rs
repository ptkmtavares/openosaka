//! Reading the schema of the design (`extras.openosaka.physics`) from JSON: every number is range-checked and every
//! unknown key is refused.
use super::skirt::{SKIRT_DRAPE, SKIRT_SILHOUETTE_HOLD, SKIRT_SKIN, SKIRT_SWING};
use super::{
    CapsuleDef, ClothProfile, Cut, Drape, Gravity, HAIR_ROOTS, HAIR_STRANDS, HairDef, MAX_ADDED_STRANDS, MAX_CAPSULES,
    MAX_CLOTH_PROFILES, MAX_NAME, MAX_STRAND_JOINTS, MAX_VOLUMES, Meets, NodeCapsule, NodePhysics, PhysicsDef,
    RestSwing, Silhouette, SkinHold, Sleep, StrandDef, Swing, VolumeDef,
};
use crate::{ContentError, Result};
use serde_json::{Map, Value};

/// Most tags of a `meets` list: there are two tags, so a longer list repeats one.
pub(super) const MAX_TAGS: usize = 2;

impl ClothProfile {
    /// Reads the `physics` block of a cloth material: `class` picks the preset, every other field overrides it,
    /// every number is range-checked and an unknown key is an error naming it; `label` names the material in the errors.
    pub fn parse(value: &Value, label: &str) -> Result<Self> {
        parse_profile(value, label)
    }
}

impl PhysicsDef {
    /// Reads the schema of the design (documented in `docs/modding/Secondary-Physics.md`, aggregated per model): `body_mesh`, `head_mesh`, `capsules`,
    /// `volumes`, `cloth` (profiles by material name) and `hair`. Every number is range-checked and an unknown key is an error naming it;
    /// `label` names the document in the errors.
    pub fn parse(value: &Value, label: &str) -> Result<Self> {
        let map = object(value, label)?;
        only(map, &["body_mesh", "head_mesh", "capsules", "volumes", "cloth", "hair"], label)?;
        let body_mesh = map.get("body_mesh").map(|v| string(v, label, "body_mesh")).transpose()?;
        let head_mesh = map.get("head_mesh").map(|v| string(v, label, "head_mesh")).transpose()?;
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
        Ok(Self { body_mesh, head_mesh, capsules, volumes, cloth, hair })
    }

    /// This descriptor with the blocks `value` names in place of its own: the `[physics]` table of a rig patch, which
    /// takes `body_mesh`, `head_mesh`, `capsules` and `hair`.
    pub(crate) fn patched(mut self, value: &Value, label: &str) -> Result<Self> {
        let map = object(value, label)?;
        only(map, &["body_mesh", "head_mesh", "capsules", "hair"], label)?;
        let named = Self::parse(value, label)?;
        if named.body_mesh.is_some() {
            self.body_mesh = named.body_mesh;
        }
        if named.head_mesh.is_some() {
            self.head_mesh = named.head_mesh;
        }
        if map.contains_key("capsules") {
            self.capsules = named.capsules;
        }
        if named.hair.is_some() {
            self.hair = named.hair;
        }
        Ok(self)
    }
}

impl NodePhysics {
    /// Reads `{"capsule": {"to", "radius", "meets", "ignore_skin"}, "volume": .., "body": true, "head": true}`; `volume` is `"whole"`,
    /// `{"top": units}` or `{"cut": "whole" | {"top": units}}`. Booleans may be `1`/`0`.
    /// Every number is range-checked and an unknown key is an error naming it; `label` names the node in the errors.
    pub fn parse(value: &Value, label: &str) -> Result<Self> {
        let map = object(value, label)?;
        only(map, &["capsule", "volume", "body", "head"], label)?;
        let capsule = map.get("capsule").map(|v| parse_node_capsule(v, &format!("{label}: capsule"))).transpose()?;
        let volume = map.get("volume").map(|v| parse_node_volume(v, &format!("{label}: volume"))).transpose()?;
        let body = map.get("body").map_or(Ok(false), |v| flag(v, label, "body"))?;
        let head = map.get("head").map_or(Ok(false), |v| flag(v, label, "head"))?;
        Ok(Self { capsule, volume, body, head })
    }
}

fn parse_node_capsule(value: &Value, label: &str) -> Result<NodeCapsule> {
    let map = object(value, label)?;
    only(map, &["to", "radius", "meets", "ignore_skin"], label)?;
    capsule_attributes(map, label)
}

fn capsule_attributes(map: &Map<String, Value>, label: &str) -> Result<NodeCapsule> {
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

// Ranges of the schema. The first group's are documented in `docs/modding/Secondary-Physics.md`; the sub-objects' are chosen to hold the
// skirt's numbers with room and to keep every divisor and exponent sane.

/// An inclusive range of a number, in the units of the field.
type Range = (f64, f64);

/// Radius of a body capsule (units): the fitted radii are 3.7 to 11.3.
const CAPSULE_RADIUS: Range = (0.01, 100.0);
/// How much of a volume's top a `top` cut keeps (units): the floor keeps 10.
const CUT_TOP: Range = (0.01, 100.0);
/// Maximum compression is bounded by the same extent as a volume cut.
const CLOTH_SINK: Range = (0.0, CUT_TOP.1);
/// Half-width of a hair strand (units): the fitted ones are 0.96 to 5.58.
const STRAND_RADIUS: Range = (0.0, 32.0);
/// Cloth clearance from a surface in world units.
const CLEARANCE: Range = (0.0, 2.0);
/// Share of tangential speed removed by friction, from zero to one.
const FRICTION: Range = (0.0, 1.0);
/// Maximum ratio of tangential displacement to push for a sticking contact.
const STICK: Range = (0.0, 16.0);
/// Maximum body-shape push per substep in world units.
const MAX_PUSH: Range = (0.1, 16.0);
/// Share of pinned-point travel available for additional push.
const DRAG: Range = (0.0, 2.0);
/// Number of link passes per stage.
const PASSES: Range = (1.0, 4.0);
/// Fraction of stiffness or speed retained, from zero to one.
const SHARE: Range = (0.0, 1.0);
/// Lean of the hem over the swing's offset.
const DRAPE_LAG: Range = (0.0, 4.0);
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

pub(super) fn object<'a>(value: &'a Value, label: &str) -> Result<&'a Map<String, Value>> {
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
    let from = match map.get("from") {
        Some(value) => string(value, label, "from")?,
        None => return fail(label, "from", "is required"),
    };
    let node = capsule_attributes(map, label)?;
    Ok(CapsuleDef { from, to: node.to, radius: node.radius, meets: node.meets, ignore_skin: node.ignore_skin })
}

fn parse_volume(value: &Value, label: &str) -> Result<VolumeDef> {
    let map = object(value, label)?;
    only(map, &["geometry", "cut", "cloth_sink"], label)?;
    let geometry = match map.get("geometry") {
        Some(value) => string(value, label, "geometry")?,
        None => return fail(label, "geometry", "is required"),
    };
    let cut = map.get("cut").map_or(Ok(Cut::Whole), |value| parse_cut(value, label))?;
    let cloth_sink = map.get("cloth_sink").map_or(Ok(0.0), |value| number(value, CLOTH_SINK, label, "cloth_sink"))?;
    Ok(VolumeDef { geometry, cut, cloth_sink: cloth_sink as f32 })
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
    only(map, &["strand_radii", "hang", "strands"], label)?;
    let strand_radii = if map.contains_key("strand_radii") {
        let radii = list(map, "strand_radii", label, HAIR_STRANDS)?;
        if radii.len() != HAIR_STRANDS {
            return fail(label, "strand_radii", format!("holds {} numbers, not {HAIR_STRANDS}", radii.len()));
        }
        let mut strand_radii = [0.0; HAIR_STRANDS];
        for (slot, value) in strand_radii.iter_mut().zip(radii) {
            *slot = number(value, STRAND_RADIUS, label, "strand_radii")? as f32;
        }
        Some(strand_radii)
    } else {
        None
    };
    let mut hang = [0.0; HAIR_ROOTS.len()];
    if let Some(value) = map.get("hang") {
        let label = format!("{label}: hang");
        let roots = object(value, &label)?;
        only(roots, &HAIR_ROOTS, &label)?;
        for (slot, root) in hang.iter_mut().zip(HAIR_ROOTS) {
            *slot = field(roots, root, SHARE, 0.0, &label)?;
        }
    }
    let strands = list(map, "strands", label, MAX_ADDED_STRANDS)?
        .iter()
        .enumerate()
        .map(|(index, value)| parse_strand(value, &format!("{label}: strands[{index}]")))
        .collect::<Result<Vec<_>>>()?;
    let mut seen: Vec<&str> = Vec::new();
    for joint in strands.iter().flat_map(|strand| &strand.joints) {
        if seen.contains(&joint.as_str()) {
            return fail(label, "strands", format!("name the joint `{joint}` twice"));
        }
        seen.push(joint);
    }
    Ok(HairDef { strand_radii, hang, strands })
}

fn parse_strand(value: &Value, label: &str) -> Result<StrandDef> {
    let map = object(value, label)?;
    only(map, &["joints", "radius", "hang"], label)?;
    let joints = list(map, "joints", label, MAX_STRAND_JOINTS)?
        .iter()
        .map(|joint| string(joint, label, "joints"))
        .collect::<Result<Vec<_>>>()?;
    if joints.len() < 2 {
        return fail(label, "joints", "must name a root and at least one joint below it");
    }
    let radius = match map.get("radius") {
        Some(value) => number(value, STRAND_RADIUS, label, "radius")? as f32,
        None => return fail(label, "radius", "is required"),
    };
    Ok(StrandDef { joints, radius, hang: field(map, "hang", SHARE, 1.0, label)? })
}

pub(super) fn parse_profile(value: &Value, label: &str) -> Result<ClothProfile> {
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
            "drape",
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
        drape: optional(map, "drape", preset.drape.unwrap_or(SKIRT_DRAPE), preset.drape, label, parse_drape)?,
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

fn parse_drape(value: &Value, base: Drape, label: &str) -> Result<Drape> {
    let map = object(value, label)?;
    only(map, &["hold", "lag"], label)?;
    Ok(Drape {
        hold: field(map, "hold", SHARE, base.hold, label)?,
        lag: field(map, "lag", DRAPE_LAG, base.lag, label)?,
    })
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
            Some([offset, speed]) => RestSwing {
                offset: number(offset, SLEEP_MOVE, label, "swing")? as f32,
                speed: number(speed, SLEEP_MOVE, label, "swing")? as f32,
            },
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
