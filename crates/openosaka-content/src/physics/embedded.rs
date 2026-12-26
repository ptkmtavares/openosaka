//! The base game's descriptor, embedded as `physics_base.json`, and the choice between it and a model's own.
use super::PhysicsDef;
use super::parse::object;
use crate::model::ModelAsset;
use crate::{ContentError, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;

/// The embedded base descriptor: today's tables of the modern physics, keyed by model name.
const BASE_JSON: &str = include_str!("../physics_base.json");

/// The embedded base descriptor, parsed once.
static BASE: LazyLock<HashMap<String, PhysicsDef>> = LazyLock::new(|| {
    #[expect(
        clippy::expect_used,
        reason = "the embedded descriptor is a compile-time constant checked by the embedded_descriptor_parses test"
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

static NOTHING: PhysicsDef = PhysicsDef {
    body_mesh: None,
    head_mesh: None,
    capsules: Vec::new(),
    volumes: Vec::new(),
    cloth: Vec::new(),
    hair: None,
};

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

/// [`effective`] as a descriptor `model` can carry as its own. The game skips what the base entry names and an actor of a mod
/// lacks, but a model's own data has to resolve, so those parts are left out of a base entry.
pub(crate) fn inherited(model: &ModelAsset) -> PhysicsDef {
    if let Some(own) = &model.physics {
        return own.clone();
    }
    let mut def = effective(model).clone();
    let mesh = |name: &String| model.meshes.iter().any(|mesh| &mesh.name == name);
    let node = |name: &String| model.nodes.iter().any(|node| &node.name == name);
    def.body_mesh = def.body_mesh.filter(mesh);
    def.head_mesh = def.head_mesh.filter(mesh);
    def.capsules.retain(|capsule| node(&capsule.from) && node(&capsule.to));
    def.volumes.retain(|volume| model.geometries.iter().any(|geometry| geometry.name == volume.geometry));
    def.cloth
        .retain(|(name, _)| model.materials.iter().any(|material| &material.name == name && material.cloth.is_some()));
    def
}
