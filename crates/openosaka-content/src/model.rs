//! Decoding a GLB model into a [`ModelAsset`]. The document is read in steps, each in its own module: the container and
//! its accessors (`glb`), the textures, the materials, the node tree and skin (`scene`), the meshes and the physics
//! descriptor. A failure in an earlier step is reported before a later one.
mod asset;
mod descriptor;
/// Shared GLB and glTF binary readers.
pub mod glb;
mod light;
mod materials;
mod meshes;
mod scene;
mod textures;

pub use asset::{
    ClothDef, GeometryDef, MaterialDef, MeshDef, ModelAsset, NO_TEXTURE, NodeReference, PrimitiveMode, SceneNode,
    ShaderKind, SubmeshDef, TextureRecord, TransformNode,
};
pub(crate) use asset::{ClothLayout, DEFAULT_ATTRIBUTE, MESH_ATTRIBUTE, SOURCE_TYPE_SKINNED, bind_tail, cloth_layout};
pub(crate) use glb::{
    AccessorRequest, AccessorSpan, AccessorType, ChunkPolicy, ComponentType, check_accessor_type, parse_glb_chunks,
    parse_json, split_glb,
};
pub use light::{LightDef, MAX_LIGHT_RADIUS, MAX_MODEL_LIGHTS};
pub(crate) use meshes::MAX_PALETTE_JOINTS;

use crate::Result;
use textures::TextureNames;

/// Decodes a GLB model named `name` into a [`ModelAsset`].
pub fn decode_glb_model(name: &str, bytes: &[u8]) -> Result<ModelAsset> {
    let label = format!("model {name}");
    let (json, bin) = parse_glb_chunks(&label, bytes)?;
    let names = TextureNames::new(&label, &json);
    let texture_records = textures::records(&label, &json, &names)?;
    let mut materials = materials::read(&label, &json, &names)?;
    let mut graph = scene::read(&label, &json)?;
    let skin_joint_names = scene::bind_skin(&label, &json, bin, &mut graph)?;
    let (meshes, geometries) = meshes::read(&label, &json, bin, &mut materials, &skin_joint_names)?;
    let physics = descriptor::physics_of(&label, &json, &materials, &meshes)?;
    let lights = light::lights_of(&label, &json, graph.scene_nodes())?;
    let scene::SceneGraph { nodes, transforms, roots, .. } = graph;
    Ok(ModelAsset {
        name: name.to_owned(),
        nodes,
        transforms,
        materials,
        geometries,
        meshes,
        roots,
        textures: texture_records,
        physics,
        lights,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ContentError;

    /// A JSON-only GLB (no BIN chunk) around `json`.
    fn glb(json: &str) -> Vec<u8> {
        let mut chunk = json.as_bytes().to_vec();
        while !chunk.len().is_multiple_of(4) {
            chunk.push(b' ');
        }
        let mut out = b"glTF".to_vec();
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(20 + chunk.len() as u32).to_le_bytes());
        out.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&chunk);
        out
    }

    fn contract(json: &str) -> String {
        match decode_glb_model("hostile", &glb(json)) {
            Err(ContentError::Contract(message)) => message,
            other => panic!("expected a contract error, got {other:?}"),
        }
    }

    #[test]
    fn a_valid_two_node_hierarchy_decodes() {
        let model = decode_glb_model(
            "ok",
            &glb(r#"{"nodes":[{"name":"A","children":[1]},{"name":"B"}],"scenes":[{"nodes":[0]}]}"#),
        )
        .unwrap();
        assert_eq!((model.roots.as_slice(), model.nodes[1].parent), (&[0][..], Some(0)));
    }

    #[test]
    fn an_out_of_range_mesh_index_is_refused() {
        let message = contract(r#"{"nodes":[{"name":"A","mesh":0}],"scenes":[{"nodes":[0]}]}"#);
        assert!(message.contains("node A: mesh index 0 out of range"), "{message}");
    }

    #[test]
    fn a_root_with_a_parent_is_refused() {
        let message = contract(r#"{"nodes":[{"name":"A","children":[1]},{"name":"B"}],"scenes":[{"nodes":[0,1]}]}"#);
        assert!(message.contains("scene root B has parent A"), "{message}");
    }

    #[test]
    fn a_parent_cycle_is_refused() {
        let message =
            contract(r#"{"nodes":[{"name":"A","children":[1]},{"name":"B","children":[0]}],"scenes":[{"nodes":[0]}]}"#);
        assert!(message.contains("has parent"), "{message}");
        // A cycle not reachable from the roots.
        let message = contract(
            r#"{"nodes":[{"name":"R"},{"name":"C","children":[2]},{"name":"D","children":[1]}],"scenes":[{"nodes":[0]}]}"#,
        );
        assert!(message.contains("node C is in a parent cycle"), "{message}");
    }
}
