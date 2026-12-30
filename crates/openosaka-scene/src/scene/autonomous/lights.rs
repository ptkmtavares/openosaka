//! The lights a mod adds, the tint a script puts on the room's own light and the screen effect it runs over the room. Not
//! in the original.
//!
//! A light is a node of a mod's model (`extras.openosaka.light`). Each pass gathers the ones that show: the node places
//! it, the node's gates show or hide it (so a clip or `a.show` does), and the node's x scale sets how bright it is. At
//! most [`MAX_MOD_LIGHTS`] act in a frame: the strongest, by brightness times brightest channel times radius, ties going
//! to the earlier model and node.

use super::{AutonomousScene, FramePool, PoseNodeId, PoseState, PreparedDraw, PreparedLight, SceneAssets, SceneError};
use crate::scene::prepared::{MAX_MOD_LIGHTS, ModLights, PreparedModLight, PreparedScreen};

/// Brightest a node's x scale makes its light: far past what saturates the picture, and it keeps the sum finite.
const MAX_INTENSITY: f32 = 100.0;

/// One light node of the models in the room.
#[derive(Debug, Clone, Copy)]
pub(super) struct SceneLight {
    asset: usize,
    node: PoseNodeId,
    color: [f32; 3],
    radius: f32,
}

/// The light nodes of the models of `in_room` (asset indices, in any order, repeats allowed), in asset and node order.
pub(super) fn light_nodes(
    assets: &SceneAssets,
    pose: &PoseState<'_>,
    mut in_room: Vec<usize>,
) -> Result<Vec<SceneLight>, SceneError> {
    in_room.sort_unstable();
    in_room.dedup();
    let mut lights = Vec::new();
    for asset in in_room {
        for light in &assets.assets[asset].model.lights {
            let node = pose.node_for_scene_node(asset, light.node)?;
            lights.push(SceneLight { asset, node, color: light.color, radius: light.radius });
        }
    }
    Ok(lights)
}

impl AutonomousScene<'_> {
    /// Multiplies the room's own light (its point light and ambient) by `tint` from the next prepared scene on; `None`
    /// or white leaves it as it is.
    pub fn set_room_light(&mut self, tint: Option<[f32; 3]>) {
        self.room_light = tint.filter(|tint| *tint != [1.0; 3]);
    }

    /// Runs the screen effect of the shader `effect` at its fade, and gives the mods' shaders `seconds`, from the next
    /// prepared scene on. A shader no loaded model or rule names draws nothing.
    pub fn set_screen(&mut self, effect: Option<(&str, f32)>, seconds: f32) {
        self.screen = effect.and_then(|(shader, fade)| {
            let effect = self.assets.effects.iter().position(|candidate| candidate.name == shader)?;
            Some(PreparedScreen { effect, fade })
        });
        self.shader_seconds = seconds;
    }

    /// Applies the room tint to the point light and to the ambient of the draws it lights. `draws` are those of the main
    /// view, so the interface keeps its light.
    pub(super) fn tint_room(&self, light: &mut PreparedLight<'_>, draws: &mut [PreparedDraw<'_, '_>]) {
        let Some(tint) = self.room_light else { return };
        let multiply = |color: &mut [f32; 4]| {
            for (channel, factor) in color.iter_mut().zip(tint) {
                *channel *= factor;
            }
        };
        multiply(&mut light.rgba);
        for draw in draws.iter_mut().filter(|draw| draw.light_index == 0) {
            multiply(&mut draw.ambient);
        }
    }

    /// The lights of mods that show in this pass.
    pub(super) fn mod_lights(&mut self, epoch: u64) -> Result<ModLights, SceneError> {
        gather(&self.pose, epoch, &self.light_nodes, &self.prop_roots, &mut self.cache.mod_lights)
    }
}

/// The strongest lights offered so far, strongest first, each with its strength.
#[derive(Default)]
struct Strongest {
    lights: [PreparedModLight; MAX_MOD_LIGHTS],
    strengths: [f32; MAX_MOD_LIGHTS],
    count: usize,
}

impl Strongest {
    /// Puts `light` after every one at least as strong; a light weaker than all of a full list is left out, and the
    /// weakest makes room.
    fn insert(&mut self, strength: f32, light: PreparedModLight) {
        let at = self.strengths[..self.count].iter().position(|&other| strength > other).unwrap_or(self.count);
        if at == MAX_MOD_LIGHTS {
            return;
        }
        let kept = self.count.min(MAX_MOD_LIGHTS - 1);
        self.lights.copy_within(at..kept, at + 1);
        self.strengths.copy_within(at..kept, at + 1);
        self.lights[at] = light;
        self.strengths[at] = strength;
        self.count = kept + 1;
    }
}

/// The lights of `nodes` that show in pose `epoch`, in a vector of `pool`; `prop_roots` are the elements of the props by
/// asset index, whose gate hides the whole model.
pub(super) fn gather(
    pose: &PoseState<'_>,
    epoch: u64,
    nodes: &[SceneLight],
    prop_roots: &[Option<PoseNodeId>],
    pool: &mut FramePool<PreparedModLight>,
) -> Result<ModLights, SceneError> {
    if nodes.is_empty() {
        return Ok(ModLights::default());
    }
    let mut shown = Strongest::default();
    for (id, light) in (0..).zip(nodes) {
        let intensity = pose.local_scalars(light.node)?[6].min(MAX_INTENSITY);
        let strength = intensity * light.color.into_iter().fold(0.0, f32::max) * light.radius;
        // A negative or unusable scale and a black colour light nothing.
        if !(intensity > 0.0 && strength > 0.0) || !pose.render_enabled(light.node)? {
            continue;
        }
        if let Some(&Some(root)) = prop_roots.get(light.asset)
            && pose.render_gate(root)? == 0.0
        {
            continue;
        }
        let world = pose.global_peek(light.node, epoch)?;
        shown.insert(
            strength,
            PreparedModLight {
                id,
                world_position: [world[12], world[13], world[14]],
                radius: light.radius,
                color: light.color.map(|channel| channel * intensity),
            },
        );
    }
    if shown.count == 0 {
        return Ok(ModLights::default());
    }
    let mut lights = pool.checkout();
    lights.make_mut().extend_from_slice(&shown.lights[..shown.count]);
    Ok(pool.finish(lights).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Asset;
    use openosaka_content::{LightDef, ModelAsset, NodeReference, Origin, SceneNode, TransformNode};

    /// The actor model the pose needs, with one more node per light of `bulbs`: its x position and x scale.
    fn model(bulbs: &[(f32, f32, [f32; 3], f32)]) -> ModelAsset {
        let transform = |name: String, x: f32, scale: f32, bind_tail| TransformNode {
            name,
            attribute: 1,
            scalars: [x, 0.0, 0.0, 0.0, 0.0, 0.0, scale, 1.0, 1.0],
            bind_tail,
        };
        let mut transforms = vec![
            transform("osakaRoot".into(), 0.0, 1.0, None),
            transform("osaka2002".into(), 0.0, 1.0, Some([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0])),
        ];
        let mut lights = Vec::new();
        for (index, &(x, scale, color, radius)) in bulbs.iter().enumerate() {
            lights.push(LightDef { node: transforms.len(), color, radius });
            transforms.push(transform(format!("bulb{index}"), x, scale, None));
        }
        let nodes = (0..transforms.len())
            .map(|index| SceneNode {
                name: transforms[index].name.clone(),
                attribute: 4,
                parent: None,
                children: Vec::new(),
                reference: NodeReference::Transform(index),
            })
            .collect();
        ModelAsset {
            name: "OSAKA".into(),
            nodes,
            transforms,
            materials: Vec::new(),
            geometries: Vec::new(),
            meshes: Vec::new(),
            roots: (0..lights.len() + 2).collect(),
            textures: Vec::new(),
            physics: None,
            lights,
        }
    }

    fn assets(model: ModelAsset) -> SceneAssets {
        SceneAssets {
            assets: vec![Asset {
                name: "OSAKA".into(),
                model,
                resources: Vec::new(),
                material_bones: Vec::new(),
                material_resources: Vec::new(),
                layer: Origin::Base,
                geometry_bounds: Vec::new(),
            }],
            textures: Vec::new(),
            texture_file_indices: Default::default(),
            texture_name_indices: Default::default(),
            decorations: Vec::new(),
            prop_clips: Vec::new(),
            source_asset_count: 1,
            worn_start: 1,
            speeches: Vec::new(),
            balloons: Vec::new(),
            overlay_demand: (0, 0),
            actor_asset: Some(0),
            effects: Vec::new(),
        }
    }

    #[test]
    fn a_light_follows_its_nodes_place_scale_and_gates() {
        let assets = assets(model(&[
            (5.0, 1.0, [1.0, 0.0, 0.0], 10.0),
            (6.0, 0.5, [0.0, 1.0, 0.0], 10.0),
            (7.0, 0.0, [0.0, 0.0, 1.0], 10.0),
        ]));
        let mut pose =
            PoseState::from_scene_assets(&assets, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0], [1.0; 3]).unwrap();
        let nodes = light_nodes(&assets, &pose, vec![0, 0]).unwrap();
        let shown = |pose: &PoseState<'_>, prop: &[Option<PoseNodeId>]| {
            let lights = gather(pose, 1, &nodes, prop, &mut FramePool::default()).unwrap();
            lights.as_slice().iter().map(|l| (l.id, l.world_position[0], l.color)).collect::<Vec<_>>()
        };
        assert_eq!(
            shown(&pose, &[]),
            [(0, 5.0, [1.0, 0.0, 0.0]), (1, 6.0, [0.0, 0.5, 0.0])],
            "the stronger first; a node scaled to 0 is off"
        );
        let first = pose.find_node(0, "bulb0").unwrap();
        pose.set_render_gate(first, 0.0).unwrap();
        assert_eq!(shown(&pose, &[]), [(1, 6.0, [0.0, 0.5, 0.0])], "a hidden node is off");
        let root = pose.find_node(0, "bulb2").unwrap();
        pose.set_render_gate(root, 0.0).unwrap();
        assert!(shown(&pose, &[Some(root)]).is_empty(), "a hidden prop element hides its whole model");
    }

    #[test]
    fn a_frame_holds_the_eight_strongest_lights_in_order() {
        let white = [1.0; 3];
        // Ten lights; the radius sets the strength, two of them tie.
        let radii = [1.0, 9.0, 5.0, 5.0, 2.0, 10.0, 8.0, 7.0, 6.0, 3.0];
        let bulbs: Vec<_> = radii.iter().map(|&radius| (0.0, 1.0, white, radius)).collect();
        let assets = assets(model(&bulbs));
        let pose =
            PoseState::from_scene_assets(&assets, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0], [1.0; 3]).unwrap();
        let nodes = light_nodes(&assets, &pose, vec![0]).unwrap();
        let lights = gather(&pose, 1, &nodes, &[], &mut FramePool::default()).unwrap();
        let ids: Vec<_> = lights.as_slice().iter().map(|light| light.id).collect();
        assert_eq!(ids, [5, 1, 6, 7, 8, 2, 3, 9]);
    }
}
