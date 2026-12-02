use openosaka_content::model::{GeometryDef, PrimitiveMode};

#[test]
fn triangles_preserve_strip_winding_and_remove_degenerates() {
    for (mode, indices, expected) in [
        (PrimitiveMode::Triangles, &[0u16, 1, 2, 2, 2, 3][..], vec![[0, 1, 2]]),
        (PrimitiveMode::TriangleStrip, &[0u16, 1, 2, 3, 3, 4, 5][..], vec![[0, 1, 2], [2, 1, 3], [3, 4, 5]]),
    ] {
        let geometry = GeometryDef {
            name: "test".into(),
            vertex_count: 6,
            vertex_bytes: Vec::new(),
            index_bytes: indices.iter().flat_map(|index| index.to_le_bytes()).collect(),
            index_count: indices.len() as u32,
            mode,
            stride: 0,
            mask: 0,
        };
        assert_eq!(geometry.triangles_iter().collect::<Vec<_>>(), expected);
        assert_eq!(geometry.triangles(), expected);
    }
}
