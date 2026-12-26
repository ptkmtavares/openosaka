//! `models/<NAME>.shapes.toml`: a model written as text, a tree of named nodes with simple shapes and a table of
//! materials.

use super::mesh::{self, Mesh, Placement, Vec3};
use super::{Images, MAX_COORDINATE, Material, Node, coordinates, facing_camera, model_glb, position};
use crate::Result;
use crate::modpack::build::{Input, Output};
use crate::modpack::reject;
use openosaka_content::Places;
use openosaka_content::model::LightDef;
use openosaka_content::mods::RESERVED_NODE_PREFIX;
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::f32::consts::{FRAC_PI_2, PI};

/// Most bytes of a file.
const MAX_BYTES: usize = 128 * 1024;
/// Most `[[node]]` tables.
const MAX_NODES: usize = 128;
/// Most shapes in one model.
const MAX_SHAPES: usize = 512;
/// Most materials.
const MAX_MATERIALS: usize = 16;
/// Most points of a `tube`, `ribbon` or `lathe`.
const MAX_POINTS: usize = 64;
/// Most vertices all the shapes make together.
const MAX_VERTICES: usize = 200_000;
/// Longest node or material name.
const MAX_NAME: usize = 64;
/// Sides of a round shape.
const SEGMENTS: std::ops::RangeInclusive<u32> = 3..=64;
/// Rows of a sphere from pole to pole.
const RINGS: std::ops::RangeInclusive<u32> = 2..=32;
/// Sides of a round shape that does not say.
const DEFAULT_SEGMENTS: u32 = 16;
/// Most times a texture repeats across a shape.
const MAX_REPEAT: f32 = 100.0;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    /// Where the model's origin stands in the room, for the sprites.
    origin: Option<toml::Value>,
    #[serde(default)]
    material: BTreeMap<String, RawMaterial>,
    #[serde(default)]
    node: Vec<RawNode>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawMaterial {
    colour: Option<Vec<f32>>,
    image: Option<String>,
    effect: Option<String>,
    #[serde(default)]
    unlit: bool,
    emissive: Option<[f32; 3]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNode {
    name: String,
    parent: Option<String>,
    position: Option<toml::Value>,
    rotation: Option<[f32; 3]>,
    scale: Option<toml::Value>,
    light: Option<RawLight>,
    #[serde(default)]
    shape: Vec<RawShape>,
}

/// A coloured light where the node is.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLight {
    colour: Vec3,
    radius: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawShape {
    kind: String,
    material: Option<String>,
    position: Option<[f32; 3]>,
    rotation: Option<[f32; 3]>,
    repeat: Option<[f32; 2]>,
    size: Option<Vec<f32>>,
    radius: Option<toml::Value>,
    height: Option<f32>,
    width: Option<f32>,
    facing: Option<[f32; 3]>,
    points: Option<Vec<[f32; 3]>>,
    profile: Option<Vec<[f32; 2]>>,
    segments: Option<u32>,
    rings: Option<u32>,
    caps: Option<bool>,
}

/// The kinds of shape, each with the fields it reads besides `material`, `position`, `rotation` and `repeat`.
const KINDS: [(&str, &[&str]); 8] = [
    ("box", &["size"]),
    ("sphere", &["radius", "segments", "rings"]),
    ("cylinder", &["radius", "height", "segments", "caps"]),
    ("tube", &["points", "radius", "segments", "caps"]),
    ("ribbon", &["points", "width", "facing"]),
    ("plane", &["size"]),
    ("sprite", &["size"]),
    ("lathe", &["profile", "segments"]),
];

/// The model and images of `models/<NAME>.shapes.toml`; `input.stem` is `<NAME>.shapes`.
pub(in crate::modpack) fn convert(input: &Input<'_>) -> Result<Vec<Output>> {
    let stem = input.stem.get(..input.stem.len() - ".shapes".len()).unwrap_or_default();
    let name = if stem.starts_with("openosaka-mod/") { stem } else { stem.rsplit('/').next().unwrap_or(stem) };
    if input.bytes.len() > MAX_BYTES {
        return Err(reject(format!("the file exceeds {MAX_BYTES} bytes")));
    }
    let text = std::str::from_utf8(&input.bytes).map_err(|_| reject("not UTF-8"))?;
    let mut images = Images::new(input, name);
    let origin = input.ctx.decoration_position(name);
    let (nodes, materials) =
        build(text, input.ctx.places(), origin, &mut |field, image| images.mods_own(field, image))?;
    let glb = model_glb(name, nodes, &materials)?;
    let mut outputs = vec![Output { logical: format!("{}/{stem}", input.dir), ext: "glb", bytes: glb, derived: false }];
    outputs.append(&mut images.outputs);
    Ok(outputs)
}

/// The names of the nodes a file declares; none for one that is no list of them, which the build refuses.
pub(in crate::modpack) fn node_names(bytes: &[u8]) -> Vec<String> {
    let file = std::str::from_utf8(bytes).ok().and_then(|text| toml::from_str::<File>(text).ok());
    file.into_iter().flat_map(|file| file.node).map(|node| node.name).collect()
}

/// The nodes and materials the text describes. `placed` is where a decoration puts the model; `image` answers the
/// texture a material's `image` names.
fn build(
    text: &str,
    places: &Places,
    placed: Option<Vec3>,
    image: &mut dyn FnMut(&str, &str) -> Result<String>,
) -> Result<(Vec<Node>, Vec<Material>)> {
    let file: File = toml::from_str(text).map_err(|error| reject(error.to_string()))?;
    let origin = match (&file.origin, placed) {
        (_, Some(placed)) => placed,
        (Some(value), None) => position("`origin`", value, places)?,
        (None, None) => [0.0; 3],
    };
    if file.node.is_empty() || file.node.len() > MAX_NODES {
        return Err(reject(format!("1 to {MAX_NODES} `[[node]]` tables are needed, not {}", file.node.len())));
    }
    if file.material.len() > MAX_MATERIALS {
        return Err(reject(format!("at most {MAX_MATERIALS} materials, not {}", file.material.len())));
    }
    let mut materials = Vec::with_capacity(file.material.len() + 1);
    for (name, raw) in &file.material {
        materials.push(material(name, raw, image)?);
    }
    let parents = parents(&file.node)?;
    let mut nodes = Vec::with_capacity(file.node.len());
    let mut placements = Vec::with_capacity(file.node.len());
    for (raw, &parent) in file.node.iter().zip(&parents) {
        let here = format!("node `{}`", raw.name);
        let shift = match &raw.position {
            Some(value) => position(&format!("{here}: `position`"), value, places)?,
            None => [0.0; 3],
        };
        let turn = degrees(&format!("{here}: `rotation`"), raw.rotation)?;
        let size = node_scale(&here, raw.scale.as_ref())?;
        let mut node = Node::new(raw.name.clone(), parent);
        node.rest = [shift[0], shift[1], shift[2], turn[0], turn[1], turn[2], size[0], size[1], size[2]];
        if let Some(light) = &raw.light {
            let block = json!({ "color": light.colour, "radius": light.radius });
            LightDef::parse(0, &block, &here).map_err(|error| reject(error.to_string()))?;
            node.light = Some(block);
        }
        nodes.push(node);
        placements.push(Placement::new(shift, turn, size));
    }
    let (mut shapes, mut vertices, mut white) = (0, 0, None);
    for (index, raw) in file.node.iter().enumerate() {
        for (number, shape) in raw.shape.iter().enumerate() {
            let here = format!("node `{}`, shape {} ({})", raw.name, number + 1, shape.kind);
            shapes += 1;
            if shapes > MAX_SHAPES {
                return Err(reject(format!("{here}: at most {MAX_SHAPES} shapes")));
            }
            let used = match &shape.material {
                Some(wanted) => file
                    .material
                    .keys()
                    .position(|name| name == wanted)
                    .ok_or_else(|| reject(format!("{here}: `material`: there is no `[material.{wanted}]`")))?,
                None => *white.get_or_insert_with(|| {
                    materials.push(plain("default", [1.0; 4]));
                    materials.len() - 1
                }),
            };
            // A sprite is built where it stands in the room and brought back into the node.
            let chain = std::iter::successors(Some(index), |&at| parents[at]);
            let built = mesh_of(&here, shape, &|local| {
                let room = chain.clone().fold(local, |point, at| placements[at].point(point));
                mesh::add(room, origin)
            })?;
            let mut mesh = match built {
                Built::Local(mesh) => mesh,
                Built::Room(mut mesh) => {
                    let back: Vec<usize> = chain.clone().collect();
                    mesh.map(
                        |p| {
                            back.iter().rev().fold(mesh::sub(p, origin), |point, &at| placements[at].local_point(point))
                        },
                        |n| back.iter().rev().fold(n, |normal, &at| placements[at].local_normal(normal)),
                    );
                    mesh
                }
            };
            if let Some(repeat) = shape.repeat {
                if !repeat.iter().all(|v| *v > 0.0 && *v <= MAX_REPEAT) {
                    return Err(reject(format!("{here}: `repeat`: two numbers above 0, at most {MAX_REPEAT}")));
                }
                mesh.repeat(repeat);
            }
            vertices += mesh.positions.len();
            if vertices > MAX_VERTICES {
                return Err(reject(format!(
                    "{here}: the shapes make more than {MAX_VERTICES} vertices: use fewer `segments` or shapes"
                )));
            }
            nodes[index].draw(used, &mesh);
        }
    }
    if shapes == 0 {
        return Err(reject("no node has a `[[node.shape]]`: there is nothing to draw"));
    }
    Ok((nodes, materials))
}

/// An untextured material of one colour that the room's light falls on.
fn plain(name: &str, rgba: [f32; 4]) -> Material {
    Material { name: name.to_owned(), rgba, image: None, glow: [0.0; 3], effect: None }
}

fn material(name: &str, raw: &RawMaterial, image: &mut dyn FnMut(&str, &str) -> Result<String>) -> Result<Material> {
    let here = format!("material `{name}`");
    word(&here, name)?;
    let mut material = plain(name, colour(&format!("{here}: `colour`"), raw.colour.as_deref())?);
    if let Some(wanted) = &raw.image {
        material.image = Some(image(&format!("{here}: `image`"), wanted)?);
    }
    material.effect.clone_from(&raw.effect);
    material.glow = glow(&here, raw.unlit, raw.emissive)?;
    Ok(material)
}

/// `[r, g, b]` or `[r, g, b, a]` from 0 to 1; white without one.
pub(in crate::modpack) fn colour(field: &str, value: Option<&[f32]>) -> Result<[f32; 4]> {
    let Some(value) = value else { return Ok([1.0; 4]) };
    let rgba = match *value {
        [r, g, b] => [r, g, b, 1.0],
        [r, g, b, a] => [r, g, b, a],
        _ => return Err(reject(format!("{field}: `[r, g, b]` or `[r, g, b, a]`"))),
    };
    if !rgba.iter().all(|v| (0.0..=1.0).contains(v)) {
        return Err(reject(format!("{field}: every number is from 0 to 1")));
    }
    Ok(rgba)
}

/// What `unlit` and `emissive` add to the light on a material.
pub(in crate::modpack) fn glow(here: &str, unlit: bool, emissive: Option<[f32; 3]>) -> Result<[f32; 3]> {
    match emissive {
        Some(_) if unlit => Err(reject(format!("{here}: `unlit` already shows the colour as it is: drop `emissive`"))),
        Some(add) if !add.iter().all(|v| (0.0..=1.0).contains(v)) => {
            Err(reject(format!("{here}: `emissive`: `[r, g, b]` from 0 to 1")))
        }
        Some(add) => Ok(add),
        None if unlit => Ok([1.0; 3]),
        None => Ok([0.0; 3]),
    }
}

fn word(here: &str, name: &str) -> Result<()> {
    let plain = !name.is_empty()
        && name.len() <= MAX_NAME
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if plain && !name.starts_with(RESERVED_NODE_PREFIX) {
        Ok(())
    } else {
        Err(reject(format!("{here}: a `name` is 1 to {MAX_NAME} letters, digits, `_` or `-`")))
    }
}

/// The parent of every node by its place in the list, once the names are unique and no chain of parents closes.
fn parents(nodes: &[RawNode]) -> Result<Vec<Option<usize>>> {
    let mut names = HashMap::new();
    let mut shapes = HashSet::new();
    for (index, node) in nodes.iter().enumerate() {
        word(&format!("node {}", index + 1), &node.name)?;
        if names.insert(node.name.as_str(), index).is_some() {
            return Err(reject(format!("two nodes are called `{}`", node.name)));
        }
        if !node.shape.is_empty() {
            shapes.insert(format!("{}Shape", node.name));
        }
    }
    if let Some(taken) = nodes.iter().find(|node| shapes.contains(&node.name)) {
        return Err(reject(format!(
            "node `{}`: the name is the one the mesh of another node gets (`<name>Shape`)",
            taken.name
        )));
    }
    let parents = nodes
        .iter()
        .map(|node| match &node.parent {
            Some(parent) => names
                .get(parent.as_str())
                .copied()
                .map(Some)
                .ok_or_else(|| reject(format!("node `{}`: `parent`: there is no node `{parent}`", node.name))),
            None => Ok(None),
        })
        .collect::<Result<Vec<_>>>()?;
    for (index, node) in nodes.iter().enumerate() {
        if std::iter::successors(parents[index], |&at| parents[at]).take(nodes.len()).any(|at| at == index) {
            return Err(reject(format!("node `{}`: `parent` leads back to the node itself", node.name)));
        }
    }
    Ok(parents)
}

/// Euler angles in degrees as radians.
fn degrees(field: &str, value: Option<[f32; 3]>) -> Result<Vec3> {
    let value = value.unwrap_or_default();
    Ok(coordinates(field, value)?.map(f32::to_radians))
}

/// One number for all three axes, or three.
fn node_scale(here: &str, value: Option<&toml::Value>) -> Result<Vec3> {
    let Some(value) = value else { return Ok([1.0; 3]) };
    let scale: Option<Vec3> = match value.clone().try_into::<f32>() {
        Ok(all) => Some([all; 3]),
        Err(_) => value.clone().try_into::<Vec<f32>>().ok().and_then(|list| list.try_into().ok()),
    };
    scale
        .filter(|scale| scale.iter().all(|v| *v > 0.0 && *v <= MAX_COORDINATE))
        .ok_or_else(|| reject(format!("{here}: `scale`: a number or `[x, y, z]`, above 0")))
}

/// A mesh in the node's own space, or one already set where it stands in the room.
enum Built {
    Local(Mesh),
    Room(Mesh),
}

/// The mesh of one shape. `room` answers where a point of the shape's node stands in the room.
fn mesh_of(here: &str, shape: &RawShape, room: &dyn Fn(Vec3) -> Vec3) -> Result<Built> {
    let Some((_, allowed)) = KINDS.iter().find(|(kind, _)| *kind == shape.kind) else {
        let kinds: Vec<&str> = KINDS.iter().map(|(kind, _)| *kind).collect();
        return Err(reject(format!("{here}: `kind` is one of {}", kinds.join(", "))));
    };
    let given = [
        ("size", shape.size.is_some()),
        ("radius", shape.radius.is_some()),
        ("height", shape.height.is_some()),
        ("width", shape.width.is_some()),
        ("facing", shape.facing.is_some()),
        ("points", shape.points.is_some()),
        ("profile", shape.profile.is_some()),
        ("segments", shape.segments.is_some()),
        ("rings", shape.rings.is_some()),
        ("caps", shape.caps.is_some()),
    ];
    if let Some((field, _)) = given.iter().find(|(field, given)| *given && !allowed.contains(field)) {
        return Err(reject(format!("{here}: a {} has no `{field}` (it has {})", shape.kind, allowed.join(", "))));
    }
    let length = |field: &str, value: f32| {
        if value > 0.0 && value <= MAX_COORDINATE {
            Ok(value)
        } else {
            Err(reject(format!("{here}: `{field}`: above 0, at most {MAX_COORDINATE}")))
        }
    };
    let required = |field: &str| reject(format!("{here}: `{field}` is missing"));
    let count = |field: &str, value: Option<u32>, default: u32, range: std::ops::RangeInclusive<u32>| {
        let value = value.unwrap_or(default);
        if range.contains(&value) {
            Ok(value)
        } else {
            Err(reject(format!("{here}: `{field}`: {} to {}", range.start(), range.end())))
        }
    };
    let segments = count("segments", shape.segments, DEFAULT_SEGMENTS, SEGMENTS)?;
    let radii = |wanted: usize| -> Result<Vec<f32>> {
        let value = shape.radius.as_ref().ok_or_else(|| required("radius"))?;
        let expected = || reject(format!("{here}: `radius`: a number, or a list of {wanted}"));
        let list = match value.clone().try_into::<f32>() {
            Ok(all) => vec![all; wanted],
            Err(_) => value.clone().try_into::<Vec<f32>>().map_err(|_| expected())?,
        };
        if list.len() != wanted {
            return Err(expected());
        }
        if !list.iter().all(|r| *r >= 0.0 && *r <= MAX_COORDINATE) || list.iter().all(|r| *r == 0.0) {
            return Err(reject(format!("{here}: `radius`: from 0 to {MAX_COORDINATE}, and not all 0")));
        }
        Ok(list)
    };
    let points = || -> Result<&[[f32; 3]]> {
        let points = shape.points.as_deref().ok_or_else(|| required("points"))?;
        if points.len() < 2 || points.len() > MAX_POINTS {
            return Err(reject(format!("{here}: `points`: 2 to {MAX_POINTS} of them")));
        }
        for &point in points {
            coordinates(&format!("{here}: `points`"), point)?;
        }
        Ok(points)
    };
    let pair = || -> Result<[f32; 2]> {
        match shape.size.as_deref() {
            Some(&[w, h]) => Ok([length("size", w)?, length("size", h)?]),
            _ => Err(reject(format!("{here}: `size`: `[width, height]`"))),
        }
    };
    let placement = Placement::new(
        coordinates(&format!("{here}: `position`"), shape.position.unwrap_or_default())?,
        degrees(&format!("{here}: `rotation`"), shape.rotation)?,
        [1.0; 3],
    );
    let mesh = match shape.kind.as_str() {
        "box" => match shape.size.as_deref() {
            Some(&[x, y, z]) => mesh::box_mesh([length("size", x)?, length("size", y)?, length("size", z)?]),
            _ => return Err(reject(format!("{here}: `size`: `[x, y, z]`"))),
        },
        "plane" => {
            let [w, h] = pair()?;
            let mut mesh = Mesh::default();
            mesh::quad(&mut mesh, [0.0; 3], [w / 2.0, 0.0, 0.0], [0.0, h / 2.0, 0.0]);
            mesh
        }
        "sprite" => {
            let [w, h] = pair()?;
            if shape.rotation.is_some() {
                return Err(reject(format!("{here}: a sprite turns to the camera by itself and has no `rotation`")));
            }
            let center = room(placement.point([0.0; 3]));
            let (sin, cos) = facing_camera(center).sin_cos();
            let mut mesh = Mesh::default();
            mesh::quad(&mut mesh, center, [cos * w / 2.0, 0.0, -sin * w / 2.0], [0.0, h / 2.0, 0.0]);
            return Ok(Built::Room(mesh));
        }
        "sphere" => {
            let radius = radii(1)?[0];
            let rings = count("rings", shape.rings, (segments / 2).clamp(2, 32), RINGS)?;
            let profile: Vec<[f32; 2]> = (0..=rings)
                .map(|i| {
                    let (sin, cos) = (i as f32 / rings as f32 * PI - FRAC_PI_2).sin_cos();
                    // The ends lie on the axis, not a rounding away from it.
                    [if i == 0 || i == rings { 0.0 } else { radius * cos }, radius * sin]
                })
                .collect();
            mesh::lathe(&profile, segments)
        }
        "cylinder" => {
            let radius = match shape.radius.as_ref().is_some_and(|value| value.is_array()) {
                true => radii(2)?,
                false => vec![radii(1)?[0]; 2],
            };
            let half = length("height", shape.height.ok_or_else(|| required("height"))?)? / 2.0;
            let mut profile = vec![[radius[0], -half], [radius[1], half]];
            if shape.caps.unwrap_or(true) {
                profile.insert(0, [0.0, -half]);
                profile.push([0.0, half]);
            }
            // A cone's tip is one point, not a cap of no width.
            profile.dedup();
            mesh::lathe(&profile, segments)
        }
        "lathe" => {
            let profile = shape.profile.as_deref().ok_or_else(|| required("profile"))?;
            let valid = |p: &[f32; 2]| p[0] >= 0.0 && p[0] <= MAX_COORDINATE && p[1].abs() <= MAX_COORDINATE;
            let mut distinct = profile.to_vec();
            distinct.dedup();
            if distinct.len() < 2
                || profile.len() > MAX_POINTS
                || !profile.iter().all(valid)
                || profile.iter().all(|p| p[0] == 0.0)
            {
                return Err(reject(format!(
                    "{here}: `profile`: 2 to {MAX_POINTS} `[radius, height]` points, radii from 0 and not all on the axis"
                )));
            }
            mesh::lathe(profile, segments)
        }
        "tube" => {
            let points = points()?;
            let radii = radii(points.len())?;
            mesh::tube(points, &radii, segments, shape.caps.unwrap_or(true))
                .map_err(|why| reject(format!("{here}: {why}")))?
        }
        _ => {
            let width = length("width", shape.width.ok_or_else(|| required("width"))?)?;
            let facing = mesh::unit(shape.facing.unwrap_or([0.0, 0.0, 1.0]))
                .ok_or_else(|| reject(format!("{here}: `facing`: a direction, not `[0, 0, 0]`")))?;
            mesh::ribbon(points()?, width, facing).map_err(|why| reject(format!("{here}: {why}")))?
        }
    };
    let mut mesh = mesh;
    mesh.place(&placement);
    Ok(Built::Local(mesh))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<(Vec<Node>, Vec<Material>)> {
        let places = Places::parse("[desk]\nposition = [10, 0, 20]").unwrap();
        build(text, &places, None, &mut |_, image| Ok(image.to_owned()))
    }

    fn shape(body: &str) -> String {
        format!("[[node]]\nname = \"a\"\n[[node.shape]]\n{body}\n")
    }

    #[test]
    fn a_value_out_of_bounds_names_its_field() {
        for (case, text, named) in [
            ("unknown kind", shape("kind = \"blob\""), "`kind`"),
            ("unknown key", shape("kind = \"box\"\nsize = [1, 1, 1]\ncolor = [1, 1, 1]"), "color"),
            ("field of another kind", shape("kind = \"box\"\nsize = [1, 1, 1]\nheight = 2"), "`height`"),
            ("no size", shape("kind = \"box\""), "`size`"),
            ("flat size", shape("kind = \"box\"\nsize = [1, 0, 1]"), "`size`"),
            ("few segments", shape("kind = \"sphere\"\nradius = 1\nsegments = 2"), "`segments`"),
            ("many rings", shape("kind = \"sphere\"\nradius = 1\nrings = 99"), "`rings`"),
            ("no radius", shape("kind = \"cylinder\"\nheight = 2"), "`radius`"),
            ("three radii", shape("kind = \"cylinder\"\nradius = [1, 2, 3]\nheight = 2"), "`radius`"),
            ("negative radius", shape("kind = \"sphere\"\nradius = -1"), "`radius`"),
            ("one point", shape("kind = \"tube\"\npoints = [[0, 0, 0]]\nradius = 1"), "`points`"),
            ("radius per point", shape("kind = \"tube\"\npoints = [[0, 0, 0], [0, 1, 0]]\nradius = [1]"), "`radius`"),
            ("profile on the axis", shape("kind = \"lathe\"\nprofile = [[0, 0], [0, 4]]"), "`profile`"),
            ("no width", shape("kind = \"ribbon\"\npoints = [[0, 0, 0], [1, 0, 0]]"), "`width`"),
            ("turned sprite", shape("kind = \"sprite\"\nsize = [1, 1]\nrotation = [0, 9, 0]"), "`rotation`"),
            ("no material", shape("kind = \"box\"\nsize = [1, 1, 1]\nmaterial = \"x\""), "[material.x]"),
            (
                "bright colour",
                "[material.m]\ncolour = [2, 0, 0]\n".to_owned() + &shape("kind = \"box\"\nsize = [1, 1, 1]"),
                "`colour`",
            ),
            (
                "unlit and emissive",
                "[material.m]\nunlit = true\nemissive = [1, 0, 0]\n".to_owned()
                    + &shape("kind = \"box\"\nsize = [1, 1, 1]"),
                "`emissive`",
            ),
            ("no such parent", "[[node]]\nname = \"a\"\nparent = \"b\"\n".to_owned(), "`parent`"),
            ("a cycle", "[[node]]\nname = \"a\"\nparent = \"a\"\n".to_owned(), "`parent`"),
            ("two names", "[[node]]\nname = \"a\"\n[[node]]\nname = \"a\"\n".to_owned(), "`a`"),
            ("a mirrored node", "[[node]]\nname = \"a\"\nscale = [1, -1, 1]\n".to_owned(), "`scale`"),
            ("an unknown place", "[[node]]\nname = \"a\"\nposition = \"dest\"\n".to_owned(), "`desk`"),
            (
                "a bright light",
                "[[node]]\nname = \"a\"\nlight = { colour = [2, 0, 0], radius = 9 }\n".to_owned(),
                "node `a`: light",
            ),
            ("nothing to draw", "[[node]]\nname = \"a\"\n".to_owned(), "`[[node.shape]]`"),
        ] {
            let message = read(&text).expect_err(case).to_string();
            assert!(message.contains(named), "{case}: {message}");
        }
    }

    #[test]
    fn a_sprite_faces_the_camera_however_its_node_is_turned() {
        let text = "[[node]]\nname = \"a\"\nposition = \"desk\"\nrotation = [0, 70, 0]\nscale = [2, 1, 3]\n\
                    [[node.shape]]\nkind = \"sprite\"\nsize = [4, 4]\n";
        let (nodes, _) = read(text).unwrap();
        let node = &nodes[0];
        let placement = Placement::new([10.0, 0.0, 20.0], [0.0, 70.0_f32.to_radians(), 0.0], [2.0, 1.0, 3.0]);
        let corners: Vec<Vec3> = node.parts[0].1.positions.iter().map(|&p| placement.point(p)).collect();
        let normal =
            mesh::unit(mesh::cross(mesh::sub(corners[1], corners[0]), mesh::sub(corners[2], corners[0]))).unwrap();
        let (sin, cos) = facing_camera([10.0, 0.0, 20.0]).sin_cos();
        assert!(mesh::dot(normal, [sin, 0.0, cos]) > 0.9999, "{normal:?}");
    }
}
