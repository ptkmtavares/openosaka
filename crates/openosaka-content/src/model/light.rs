//! The point light a mod's model node carries in `extras.openosaka.light` (documented in
//! `docs/modding/Model-Extras.md`): its colour and reach. The node places it, shows or hides it and, by its x scale,
//! sets how bright it is. Not in the original.

use crate::{ContentError, Result};
use serde_json::Value;

/// Widest reach of a mod's light, in room units. The room spans a few hundred, so a larger number is a mistake of units,
/// and the bound keeps its square finite.
pub const MAX_LIGHT_RADIUS: f32 = 10_000.0;

/// Most light nodes of one model: a frame shows far fewer, and every one is looked at each frame.
pub const MAX_MODEL_LIGHTS: usize = 64;

/// A coloured point light on a scene node of a model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightDef {
    /// Index of the node into [`ModelAsset::nodes`](super::ModelAsset::nodes).
    pub node: usize,
    /// Linear red, green and blue, each from 0 to 1.
    pub color: [f32; 3],
    /// Distance in room units at which the light has faded to nothing; above 0, at most [`MAX_LIGHT_RADIUS`].
    pub radius: f32,
}

impl LightDef {
    /// Reads the `light` block of a node: `color` (three numbers from 0 to 1) and `radius` (above 0, at most
    /// [`MAX_LIGHT_RADIUS`]), both required, and nothing else. `label` names the node in the errors.
    ///
    /// # Errors
    ///
    /// [`ContentError::Contract`] for a block that is no object, an unknown key, or a missing or out-of-range value.
    pub fn parse(node: usize, block: &Value, label: &str) -> Result<Self> {
        let fail = |what: String| ContentError::Contract(format!("{label}: light: {what}"));
        let map = block.as_object().ok_or_else(|| fail("must be an object with `color` and `radius`".into()))?;
        if let Some(key) = map.keys().find(|key| !matches!(key.as_str(), "color" | "radius")) {
            return Err(fail(format!("unknown key `{key}` (the keys are `color` and `radius`)")));
        }
        // A number too large for binary32 becomes infinite and is refused by the range.
        let number = |value: &Value| value.as_f64().map(|value| value as f32);
        let color = map
            .get("color")
            .and_then(Value::as_array)
            .filter(|list| list.len() == 3)
            .and_then(|list| {
                let mut color = [0.0; 3];
                for (slot, value) in color.iter_mut().zip(list) {
                    *slot = number(value).filter(|value| (0.0..=1.0).contains(value))?;
                }
                Some(color)
            })
            .ok_or_else(|| fail("`color` must be three numbers from 0 to 1".into()))?;
        let radius = map
            .get("radius")
            .and_then(number)
            .filter(|radius| *radius > 0.0 && *radius <= MAX_LIGHT_RADIUS)
            .ok_or_else(|| {
            fail(format!("`radius` must be a number above 0, at most {MAX_LIGHT_RADIUS} room units"))
        })?;
        Ok(Self { node, color, radius })
    }
}

/// The lights of the nodes of a document; `scene_node` maps a glTF node index to the scene node it became (`None` for a
/// node that is no scene node, such as an external bone, which therefore cannot carry a light).
pub(super) fn lights_of(label: &str, json: &Value, scene_node: &[Option<usize>]) -> Result<Vec<LightDef>> {
    let mut lights = Vec::new();
    for (index, gl_node) in json.get("nodes").and_then(Value::as_array).into_iter().flatten().enumerate() {
        let Some(block) = gl_node.pointer("/extras/openosaka/light") else { continue };
        let name = gl_node.get("name").and_then(Value::as_str).unwrap_or_default();
        let here = format!("{label} node {name}");
        let node =
            scene_node.get(index).copied().flatten().ok_or_else(|| {
                ContentError::Contract(format!("{here}: light: an external bone cannot carry a light"))
            })?;
        if lights.len() == MAX_MODEL_LIGHTS {
            return Err(ContentError::Contract(format!(
                "{here}: light: more than {MAX_MODEL_LIGHTS} lights in one model"
            )));
        }
        lights.push(LightDef::parse(node, block, &here)?);
    }
    Ok(lights)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_light_block_is_read_and_bad_ones_are_named() {
        let read = |block: Value| LightDef::parse(3, &block, "model lamp node bulb").map_err(|e| e.to_string());
        assert_eq!(
            read(json!({ "color": [1, 0.5, 0], "radius": 40 })),
            Ok(LightDef { node: 3, color: [1.0, 0.5, 0.0], radius: 40.0 })
        );
        for (block, said) in [
            (json!([1, 0, 0]), "must be an object"),
            (json!({ "color": [1, 0, 0], "radius": 40, "power": 2 }), "unknown key `power`"),
            (json!({ "radius": 40 }), "`color`"),
            (json!({ "color": [1, 0], "radius": 40 }), "`color`"),
            (json!({ "color": [1.5, 0, 0], "radius": 40 }), "`color`"),
            (json!({ "color": [-0.1, 0, 0], "radius": 40 }), "`color`"),
            (json!({ "color": [1, 0, 0] }), "`radius`"),
            (json!({ "color": [1, 0, 0], "radius": 0 }), "`radius`"),
            (json!({ "color": [1, 0, 0], "radius": 1e39 }), "`radius`"),
        ] {
            let error = read(block.clone()).expect_err("refused");
            assert!(error.contains("model lamp node bulb: light: ") && error.contains(said), "{block}: {error}");
        }
    }

    #[test]
    fn a_light_on_a_node_that_is_no_scene_node_is_refused() {
        let document = json!({ "nodes": [
            { "name": "bone", "extras": { "openosaka": { "light": { "color": [1, 1, 1], "radius": 1 } } } }
        ] });
        assert!(lights_of("model m", &document, &[None]).unwrap_err().to_string().contains("external bone"));
        assert_eq!(lights_of("model m", &document, &[Some(5)]).unwrap()[0].node, 5);
    }
}
