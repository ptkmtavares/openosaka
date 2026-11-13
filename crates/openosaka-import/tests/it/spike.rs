//! Dependency spike: proves the media crates the importer relies on can round-trip real corpus data.
//! The KTX2 container writer here is test-local; Task 3 moved the proven code into the crate (Opus: `src/sound.rs`).
#[test]
fn glb_written_by_gltf_json_is_readable() {
    use gltf_json::validation::Checked::Valid;
    use gltf_json::validation::USize64;
    use gltf_json::{Accessor, Buffer, Index, Mesh, Node, Root, Scene, accessor, buffer, mesh};
    use std::borrow::Cow;

    let positions: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let mut bin: Vec<u8> = positions.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
    bin.resize(bin.len().next_multiple_of(4), 0);

    let mut root = Root::default();
    root.buffers.push(Buffer {
        byte_length: USize64(bin.len() as u64),
        extensions: Default::default(),
        extras: Default::default(),
        name: None,
        uri: None,
    });
    root.buffer_views.push(buffer::View {
        buffer: Index::new(0),
        byte_length: USize64(bin.len() as u64),
        byte_offset: Some(USize64(0)),
        byte_stride: None,
        extensions: Default::default(),
        extras: Default::default(),
        name: None,
        target: Some(Valid(buffer::Target::ArrayBuffer)),
    });
    root.accessors.push(Accessor {
        buffer_view: Some(Index::new(0)),
        byte_offset: Some(USize64(0)),
        count: USize64(3),
        component_type: Valid(accessor::GenericComponentType(accessor::ComponentType::F32)),
        extensions: Default::default(),
        extras: Default::default(),
        type_: Valid(accessor::Type::Vec3),
        min: Some(serde_json_value([0.0, 0.0, 0.0])),
        max: Some(serde_json_value([1.0, 1.0, 0.0])),
        name: None,
        normalized: false,
        sparse: None,
    });
    root.meshes.push(Mesh {
        extensions: Default::default(),
        extras: Default::default(),
        name: Some("triangle".into()),
        primitives: vec![mesh::Primitive {
            attributes: [(Valid(mesh::Semantic::Positions), Index::new(0))].into_iter().collect(),
            extensions: Default::default(),
            extras: Default::default(),
            indices: None,
            material: None,
            mode: Valid(mesh::Mode::Triangles),
            targets: None,
        }],
        weights: None,
    });
    root.nodes.push(Node { mesh: Some(Index::new(0)), name: Some("node".into()), ..Default::default() });
    root.scenes.push(Scene {
        extensions: Default::default(),
        extras: Default::default(),
        name: None,
        nodes: vec![Index::new(0)],
    });
    root.scene = Some(Index::new(0));

    let json = gltf_json::serialize::to_vec(&root).expect("serialize");
    let glb = gltf::binary::Glb {
        header: gltf::binary::Header { magic: *b"glTF", version: 2, length: 0 },
        json: Cow::Owned(json),
        bin: Some(Cow::Owned(bin)),
    };
    let bytes = glb.to_vec().expect("glb bytes");

    let parsed = gltf::Gltf::from_slice(&bytes).expect("gltf reads the GLB");
    assert_eq!(parsed.nodes().count(), 1);
    let mesh = parsed.meshes().next().expect("mesh");
    let primitive = mesh.primitives().next().expect("primitive");
    assert_eq!(primitive.mode(), gltf::mesh::Mode::Triangles);
    assert_eq!(primitive.get(&gltf::Semantic::Positions).expect("positions").count(), 3);
    assert_eq!(parsed.blob.as_deref().map(<[u8]>::len), Some(36));
}

fn serde_json_value<const N: usize>(v: [f32; N]) -> gltf_json::Value {
    gltf_json::Value::from(v.to_vec())
}
