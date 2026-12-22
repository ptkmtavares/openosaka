use openosaka_content::contract::validate_model;
use openosaka_content::model::{GeometryDef, MeshDef, ModelAsset, PrimitiveMode};

#[test]
fn duplicate_geometry_and_mesh_names_are_rejected() {
    let geometry = GeometryDef {
        name: "same".into(),
        vertex_count: 0,
        vertex_bytes: vec![],
        index_bytes: vec![],
        index_count: 0,
        mode: PrimitiveMode::Triangles,
        stride: 0,
        mask: 0,
    };
    let mesh = MeshDef { name: "same".into(), submeshes: vec![] };
    let mut model = ModelAsset {
        name: "test".into(),
        nodes: vec![],
        transforms: vec![],
        materials: vec![],
        geometries: vec![geometry.clone()],
        meshes: vec![mesh.clone()],
        roots: vec![],
        textures: vec![],
        physics: None,
        lights: Vec::new(),
    };
    assert!(validate_model(&model).is_ok());
    model.geometries.push(geometry);
    assert!(validate_model(&model).unwrap_err().to_string().contains("duplicate geometry"));
    model.geometries.pop();
    model.meshes.push(mesh);
    assert!(validate_model(&model).unwrap_err().to_string().contains("duplicate mesh"));
}
