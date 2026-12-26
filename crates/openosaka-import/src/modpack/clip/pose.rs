//! The two parts of a clip file that speak of her whole body: `body`, which blends from pose to pose, and `root`, which
//! takes her through the room.

use super::keys::{Ease, Key, Reader, lower, tolerance};
use super::rig::{Vector, nearest, wrap};
use super::{Curves, NODE_COMPONENTS, ROOT, held, map};
use openosaka_content::ContentStore;
use openosaka_content::anim::TargetKind;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The pose that is the clip's `base`.
const STAND: &str = "stand";
/// Components 3 to 5 of a node are its angles.
const ANGLES: std::ops::Range<usize> = 3..6;

/// What a pose says about the nodes it names: translation, angles in radians and scale.
pub(super) type Pose = BTreeMap<String, [Option<f64>; 9]>;

/// The translation, rotation and scale of every node a frame of a clip drives.
pub(super) fn frame_pose(held: &[super::Held]) -> Pose {
    let mut pose = Pose::new();
    for value in held.iter().filter(|value| value.kind == TargetKind::Node) {
        if let Some(slot) = pose.entry(value.target.clone()).or_default().get_mut(value.component as usize) {
            *slot = Some(value.value);
        }
    }
    pose
}

/// Adds to `pose` the node values of a table such as `{ "spine1": { "rx": 20 } }`.
fn node_table(reader: &Reader<'_>, value: &Value, here: &str, pose: &mut Pose) -> Result<(), String> {
    for (node, values) in map(value, here)? {
        let here = format!("{here}.{node}");
        let slots = pose.entry(node.clone()).or_default();
        for (name, value) in map(values, &here)? {
            let component = NODE_COMPONENTS.iter().position(|known| known == name).ok_or_else(|| {
                format!("{here}: a pose has no value `{name}` (one of {})", NODE_COMPONENTS.join(", "))
            })?;
            let mut value = reader.number(value, &format!("{here}.{name}"))?;
            if ANGLES.contains(&component) {
                value = f64::from(value.to_radians() as f32);
            }
            slots[component] = Some(value);
        }
    }
    Ok(())
}

/// One entry of `poses`: a table of node values, `"<clip>@<frame>"`, or `{ "base": "<clip>@<frame>", "nodes": {..} }`.
fn pose(reader: &Reader<'_>, store: &ContentStore, value: &Value, here: &str) -> Result<Pose, String> {
    if let Some(spec) = value.as_str() {
        return Ok(frame_pose(&held(store, spec, here)?));
    }
    let object = map(value, here)?;
    let mut pose = Pose::new();
    if object.contains_key("base") || object.contains_key("nodes") {
        if let Some(key) = object.keys().find(|key| !matches!(key.as_str(), "base" | "nodes")) {
            return Err(format!("{here}: unknown key `{key}` beside `base` and `nodes`"));
        }
        if let Some(base) = object.get("base") {
            let spec = base.as_str().ok_or_else(|| format!("{here}.base: expected \"<clip>@<frame>\""))?;
            pose = frame_pose(&held(store, spec, &format!("{here}.base"))?);
        }
        if let Some(nodes) = object.get("nodes") {
            node_table(reader, nodes, &format!("{here}.nodes"), &mut pose)?;
        }
    } else {
        node_table(reader, value, here, &mut pose)?;
    }
    Ok(pose)
}

/// Adds the curves of `body`, `[frame, pose]` keys, for every value the poses move away from `stand` and no earlier
/// curve drives. `rest` is where a node rests in the model, for a value `stand` does not have.
pub(super) fn body(
    reader: &Reader<'_>,
    store: &ContentStore,
    keys: &Value,
    poses: Option<&Value>,
    stand: &Pose,
    rest: &mut dyn FnMut(&str) -> Result<[f64; 9], String>,
    curves: &mut Curves,
) -> Result<(), String> {
    let mut named = BTreeMap::new();
    if let Some(poses) = poses {
        for (name, value) in map(poses, "poses")? {
            if name == STAND {
                return Err("poses.stand: `stand` is the clip's `base`".into());
            }
            named.insert(name.as_str(), pose(reader, store, value, &format!("poses.{name}"))?);
        }
    }
    let empty = Pose::new();
    let keys: Vec<Key<&Pose>> = reader.keyed(keys, "body", |value, here| {
        let name = value.as_str().ok_or_else(|| format!("{here}: expected the name of a pose"))?;
        if name == STAND {
            return Ok(&empty);
        }
        named.get(name).ok_or_else(|| {
            let known: Vec<&str> = std::iter::once(STAND).chain(named.keys().copied()).collect();
            format!("{here}: no pose `{name}` (one of {})", known.join(", "))
        })
    })?;
    let nodes: BTreeSet<&str> = keys.iter().flat_map(|key| key.value.keys().map(String::as_str)).collect();
    for node in nodes {
        let standing = stand.get(node).copied().unwrap_or([None; 9]);
        let said: [bool; 9] =
            std::array::from_fn(|c| keys.iter().any(|key| key.value.get(node).is_some_and(|v| v[c].is_some())));
        // The model is read only for a value the poses speak of, or need for a joint's three angles, that `stand` lacks.
        let turns = ANGLES.clone().any(|c| said[c]);
        let lacking = (0..9).any(|c| standing[c].is_none() && (said[c] || turns && ANGLES.contains(&c)));
        let mut from = if lacking { rest(node)? } else { [0.0; 9] };
        for (value, standing) in from.iter_mut().zip(standing) {
            *value = standing.unwrap_or(*value);
        }
        let mut values: Vec<[f64; 9]> = keys
            .iter()
            .map(|key| {
                let own = key.value.get(node);
                std::array::from_fn(|c| own.and_then(|own| own[c]).unwrap_or(from[c]))
            })
            .collect();
        // Another way of writing the same rotation may be nearer, unless some angle of this joint is given elsewhere.
        let whole = !ANGLES.clone().any(|c| curves.has(TargetKind::Node, node, c as u32));
        let mut before: Vector = [from[3], from[4], from[5]];
        for value in &mut values {
            let angles = [value[3], value[4], value[5]];
            before = if whole { nearest(angles, before) } else { std::array::from_fn(|k| wrap(angles[k], before[k])) };
            value[3..6].copy_from_slice(&before);
        }
        for c in 0..9 {
            let component = c as u32;
            let moved = values.iter().any(|value| (value[c] - from[c]).abs() > 1e-6);
            // A value `stand` lacks is written wherever a pose speaks of it: `base` will not hold it.
            if curves.has(TargetKind::Node, node, component) || !(moved || said[c] && standing[c].is_none()) {
                continue;
            }
            let track: Vec<Key<f64>> = keys
                .iter()
                .zip(&values)
                .map(|(key, value)| Key { frame: key.frame, value: value[c], ease: key.ease })
                .collect();
            curves.set(TargetKind::Node, node, component, lower(&track, tolerance(TargetKind::Node, node, component)));
        }
    }
    Ok(())
}

/// Adds the curves of `root`: her place (`x`, `y`, `z` in room units) and heading in degrees, written on `osakaRoot`.
pub(super) fn root(reader: &Reader<'_>, value: &Value, curves: &mut Curves) -> Result<(), String> {
    const FIELDS: [&str; 4] = ["x", "y", "z", "heading"];
    let spot_at = |value: &Value, here: &str| {
        if let Some(name) = value.as_str() {
            let place = reader.places.get(name).ok_or_else(|| {
                let known: Vec<&str> = reader.places.iter().map(|(name, _)| name).collect();
                format!("{here}: no place `{name}` in places.toml (it names: {})", known.join(", "))
            })?;
            return Ok(place.fields().map(|(_, value)| Some(f64::from(value))));
        }
        let mut spot = [None; 4];
        for (name, value) in map(value, here)? {
            let field = FIELDS
                .iter()
                .position(|field| field == name)
                .ok_or_else(|| format!("{here}: unknown value `{name}` (a place's name, or {})", FIELDS.join(", ")))?;
            spot[field] = Some(reader.number(value, &format!("{here}.{name}"))?);
        }
        Ok(spot)
    };
    let keys: Vec<Key<[Option<f64>; 4]>> = match value {
        // One spot for the whole clip.
        Value::Array(_) => reader.keyed(value, "root", spot_at)?,
        _ => vec![Key { frame: 0.0, value: spot_at(value, "root")?, ease: Ease::Linear }],
    };
    let mut spots: Vec<[f64; 4]> = Vec::with_capacity(keys.len());
    for key in &keys {
        // A value a key leaves out stays where the key before it had it.
        let before = spots.last().copied().unwrap_or_default();
        let mut spot: [f64; 4] = std::array::from_fn(|f| key.value[f].unwrap_or(before[f]));
        if !spots.is_empty() {
            spot[3] -= 360.0 * ((spot[3] - before[3]) / 360.0).round();
        }
        spots.push(spot);
    }
    for (field, component) in [(0, 0), (1, 1), (2, 2), (3, 4)] {
        if curves.has(TargetKind::Node, ROOT, component) {
            continue;
        }
        let track: Vec<Key<f64>> = keys
            .iter()
            .zip(&spots)
            .map(|(key, spot)| {
                let value = spot[field];
                let value = if field == 3 { value.to_radians() } else { value };
                Key { frame: key.frame, value, ease: key.ease }
            })
            .collect();
        curves.set(TargetKind::Node, ROOT, component, lower(&track, tolerance(TargetKind::Node, ROOT, component)));
    }
    Ok(())
}
