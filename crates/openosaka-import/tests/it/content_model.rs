use openosaka_content::ContentError;
use openosaka_content::model::decode_glb_model;
use serde_json::json;

#[test]
fn rejects_primitive_with_more_than_28_joints() {
    // Build a synthetic GLB with 29 joints in skins[0].joints and 8 vertices referencing all 29 joints with weight > 0.
    let joint_count = 29usize;
    let vertex_count = 8usize;
    let mut bin = Vec::<u8>::new();
    let push_aligned = |bin: &mut Vec<u8>, data: &[u8]| -> (usize, usize) {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let offset = bin.len();
        bin.extend_from_slice(data);
        (offset, data.len())
    };

    let pos_bytes: Vec<u8> = (0..vertex_count * 3).flat_map(|i| (i as f32).to_le_bytes()).collect();
    let norm_bytes: Vec<u8> = (0..vertex_count).flat_map(|_| [0.0f32, 1.0, 0.0]).flat_map(f32::to_le_bytes).collect();
    let uv_bytes: Vec<u8> = (0..vertex_count * 2).flat_map(|_| 0.0f32.to_le_bytes()).collect();
    let idx_bytes: Vec<u8> = (0..vertex_count as u16).flat_map(u16::to_le_bytes).collect();

    // 8 vertices * 4 lanes = 32 lanes, covering joints 0..29 with weight 0.25.
    let mut joints_bytes = Vec::new();
    let mut weights_bytes = Vec::new();
    for v in 0..vertex_count {
        for lane in 0..4 {
            let j = ((v * 4 + lane) % joint_count) as u16;
            joints_bytes.extend_from_slice(&j.to_le_bytes());
            weights_bytes.extend_from_slice(&0.25f32.to_le_bytes());
        }
    }

    let mut ibm_bytes = Vec::new();
    let ident: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    for _ in 0..joint_count {
        for f in ident {
            ibm_bytes.extend_from_slice(&f.to_le_bytes());
        }
    }

    let (pos_off, pos_len) = push_aligned(&mut bin, &pos_bytes);
    let (norm_off, norm_len) = push_aligned(&mut bin, &norm_bytes);
    let (uv_off, uv_len) = push_aligned(&mut bin, &uv_bytes);
    let (idx_off, idx_len) = push_aligned(&mut bin, &idx_bytes);
    let (j_off, j_len) = push_aligned(&mut bin, &joints_bytes);
    let (w_off, w_len) = push_aligned(&mut bin, &weights_bytes);
    let (ibm_off, ibm_len) = push_aligned(&mut bin, &ibm_bytes);
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }

    let mut nodes: Vec<serde_json::Value> = (0..joint_count)
        .map(|i| {
            json!({
                "name": format!("bone_{i}"),
                "extras": { "openosaka": { "attribute": 1, "visible": true, "rest": [0.0,0.0,0.0, 0.0,0.0,0.0, 1.0,1.0,1.0] } }
            })
        })
        .collect();
    nodes.push(json!({
        "name": "testShape",
        "mesh": 0,
        "skin": 0,
        "extras": { "openosaka": { "attribute": 2, "visible": true } }
    }));
    nodes[0]["children"] = json!([joint_count]);

    let root = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "name": "TOO_MANY_JOINTS", "nodes": (0..joint_count).collect::<Vec<_>>() }],
        "nodes": nodes,
        "skins": [{
            "name": "TOO_MANY_JOINTS",
            "joints": (0..joint_count).collect::<Vec<_>>(),
            "inverseBindMatrices": 6
        }],
        "materials": [{
            "name": "skinMat",
            "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 1.0] },
            "extras": { "openosaka": { "shader": "skinned", "source_type": 4, "transparency": 0.0 } }
        }],
        "meshes": [{
            "name": "testShape",
            "primitives": [{
                "mode": 5,
                "indices": 3,
                "material": 0,
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "JOINTS_0": 4, "WEIGHTS_0": 5 },
                "extras": { "openosaka": { "influences": 4 } }
            }]
        }],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": pos_off, "byteLength": pos_len },
            { "buffer": 0, "byteOffset": norm_off, "byteLength": norm_len },
            { "buffer": 0, "byteOffset": uv_off, "byteLength": uv_len },
            { "buffer": 0, "byteOffset": idx_off, "byteLength": idx_len },
            { "buffer": 0, "byteOffset": j_off, "byteLength": j_len },
            { "buffer": 0, "byteOffset": w_off, "byteLength": w_len },
            { "buffer": 0, "byteOffset": ibm_off, "byteLength": ibm_len }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": vertex_count, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5126, "count": vertex_count, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": vertex_count, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5123, "count": vertex_count, "type": "SCALAR" },
            { "bufferView": 4, "componentType": 5123, "count": vertex_count, "type": "VEC4" },
            { "bufferView": 5, "componentType": 5126, "count": vertex_count, "type": "VEC4" },
            { "bufferView": 6, "componentType": 5126, "count": joint_count, "type": "MAT4" }
        ]
    });

    let mut json_bytes = serde_json::to_vec(&root).unwrap();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);

    let err =
        decode_glb_model("TOO_MANY_JOINTS", &glb).expect_err("29 joints in one primitive must fail with Contract");
    assert!(
        matches!(&err, ContentError::Contract(msg) if msg.contains("TOO_MANY_JOINTS") && msg.contains("28")),
        "unexpected error: {err:?}"
    );
}
