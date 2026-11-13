use crate::common::base_content;
use crate::support::{HAIR_MESH, Tree, hair_patch_glb, install_files, rename_mesh_glb, rename_node_glb};
use openosaka_content::contract::{HAIR_NAMES, validate_model, validate_osaka_model};
use openosaka_content::model::decode_glb_model;
use openosaka_content::patch::{apply_material_patch, apply_mesh_patch};
use openosaka_content::{ContentError, ContentStore, ModelAsset};

fn store() -> ContentStore {
    ContentStore::open(base_content()).expect("open base content")
}

fn osaka_glb() -> Vec<u8> {
    store().read_bytes("models/OSAKA", "glb").expect("OSAKA glb")
}

fn contract(error: ContentError) -> String {
    match error {
        ContentError::Contract(message) => message,
        other => panic!("expected a contract error, got {other:?}"),
    }
}

/// The submesh targets of `model`, resolved to `(material, geometry)` values rather than indices.
fn resolved(model: &ModelAsset, mesh: &str) -> Vec<(openosaka_content::MaterialDef, openosaka_content::GeometryDef)> {
    let mesh = model.meshes.iter().find(|m| m.name == mesh).expect("mesh");
    mesh.submeshes
        .iter()
        .map(|s| (model.materials[s.material_index].clone(), model.geometries[s.geometry_index].clone()))
        .collect()
}

/// Every submesh index is in range and agrees with the names it also carries; geometry names are unique.
fn assert_consistent(model: &ModelAsset) {
    for mesh in &model.meshes {
        for submesh in &mesh.submeshes {
            assert_eq!(model.materials[submesh.material_index].name, submesh.material, "{}", mesh.name);
            assert_eq!(model.geometries[submesh.geometry_index].name, submesh.geometry, "{}", mesh.name);
        }
    }
    let mut names: Vec<_> = model.geometries.iter().map(|g| g.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), model.geometries.len(), "duplicate geometry names");
}

fn hair_patch(factor: usize, suffix: &str) -> ModelAsset {
    decode_glb_model("OSAKA.meshes", &hair_patch_glb(&osaka_glb(), factor, suffix)).expect("decode hair patch")
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn every_base_model_satisfies_the_contract() {
    let store = store();
    for logical in store.list_prefix("models/") {
        let model = store.load_model(logical).unwrap_or_else(|e| panic!("{logical}: {e}"));
        validate_model(&model).unwrap_or_else(|e| panic!("{logical}: {e}"));
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn material_patch_changes_only_named_material() {
    let before = store().load_model("OSAKA").expect("OSAKA");
    let mut after = before.clone();
    apply_material_patch(&mut after, "[[material]]\nname = \"maruKage_m0\"\nrgba = [0.25, 0.5, 0.75, 1.0]\n")
        .expect("patch");

    let mut changed = 0;
    for (old, new) in before.materials.iter().zip(&after.materials) {
        if old.name == "maruKage_m0" {
            changed += 1;
            assert_eq!(new.rgba, [0.25, 0.5, 0.75, 1.0]);
            let mut expected = old.clone();
            expected.rgba = new.rgba;
            assert_eq!(*new, expected, "only rgba may change");
        } else {
            assert_eq!(old, new, "{}", old.name);
        }
    }
    assert!(changed > 0);
    assert_eq!((&before.meshes, &before.geometries), (&after.meshes, &after.geometries));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn material_patch_alpha_is_the_blend_channel() {
    let before = store().load_model("OSAKA").expect("OSAKA");
    let mut after = before.clone();
    apply_material_patch(&mut after, "[[material]]\nname = \"maruKage_m0\"\nalpha = 0.5\n").expect("patch");
    for (old, new) in before.materials.iter().zip(&after.materials) {
        if old.name == "maruKage_m0" {
            assert_eq!(new.rgba, [old.rgba[0], old.rgba[1], old.rgba[2], 0.5]);
        } else {
            assert_eq!(old, new);
        }
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn material_patch_unknown_name_is_error() {
    let mut model = store().load_model("OSAKA").expect("OSAKA");
    let error = contract(
        apply_material_patch(&mut model, "[[material]]\nname = \"noSuchMaterial\"\nalpha = 0.5\n")
            .expect_err("unknown"),
    );
    assert!(error.contains("noSuchMaterial"), "{error}");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn material_patch_bad_keys_and_values_are_errors() {
    for (case, toml) in [
        ("unknown key", "[[material]]\nname = \"maruKage_m0\"\ntransparency = 0.5\n"),
        ("unknown table", "[[mesh]]\nname = \"maruKage_m0\"\n"),
        ("missing name", "[[material]]\nalpha = 0.5\n"),
        ("alpha above one", "[[material]]\nname = \"maruKage_m0\"\nalpha = 1.5\n"),
        ("rgba alpha below zero", "[[material]]\nname = \"maruKage_m0\"\nrgba = [1.0, 1.0, 1.0, -0.5]\n"),
        ("rgba of three", "[[material]]\nname = \"maruKage_m0\"\nrgba = [1.0, 1.0, 1.0]\n"),
        ("nan", "[[material]]\nname = \"maruKage_m0\"\nrgba = [nan, 1.0, 1.0, 1.0]\n"),
        ("texture outside textures/", "[[material]]\nname = \"maruKage_m0\"\ntexture = \"ui/splash\"\n"),
        ("not toml", "[[material\n"),
    ] {
        let mut model = store().load_model("OSAKA").expect("OSAKA");
        let before = model.clone();
        let error = apply_material_patch(&mut model, toml).expect_err(case);
        assert!(matches!(error, ContentError::Contract(_) | ContentError::Format(_)), "{case}: {error}");
        assert_eq!(model, before, "{case}: a refused patch must not change the model");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn material_texture_swaps_the_record_and_must_exist() {
    let tree = Tree::new("patch-texture");
    install_files(
        &tree,
        "tex",
        &[(
            "models/OSAKA.materials",
            "toml",
            b"[[material]]\nname = \"maruKage_m0\"\ntexture = \"textures/OSAKA_HAIR02ETONA\"\n".to_vec(),
        )],
    );
    tree.order("tex\n");
    let store = tree.open_real();
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    let base = self::store().load_model("OSAKA").expect("base OSAKA");
    let patched = store.load_model("OSAKA").expect("patched OSAKA");

    for (old, new) in base.materials.iter().zip(&patched.materials) {
        if old.name == "maruKage_m0" {
            assert_eq!(new.texture_name.as_deref(), Some("OSAKA_HAIR02ETONA"));
            assert_eq!(new.resource, "OSAKA_HAIR02ETONA");
            let record = patched.textures.iter().find(|r| r.name == new.source_resource).expect("record");
            assert_eq!(record.logical.as_deref(), Some("OSAKA_HAIR02ETONA"));
        } else {
            assert_eq!(old, new, "{}", old.name);
        }
    }
    // Texture records already present are reused, not duplicated.
    assert_eq!(patched.textures, base.textures);

    let tree = Tree::new("patch-texture-missing");
    install_files(
        &tree,
        "tex",
        &[(
            "models/OSAKA.materials",
            "toml",
            b"[[material]]\nname = \"maruKage_m0\"\ntexture = \"textures/NO_SUCH\"\n".to_vec(),
        )],
    );
    tree.order("tex\n");
    let error = contract(tree.open_real().load_model("OSAKA").expect_err("missing texture"));
    assert!(error.contains("NO_SUCH") && error.contains("`tex`"), "{error}");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn material_texture_a_mod_ships_gets_a_new_record() {
    let tree = Tree::new("patch-texture-mod");
    let ktx2 = store().read_bytes("textures/OSAKA_HAIR02ETONA", "ktx2").expect("texture");
    install_files(
        &tree,
        "tex",
        &[
            (
                "models/OSAKA.materials",
                "toml",
                b"[[material]]\nname = \"maruKage_m0\"\ntexture = \"textures/my_hair\"\n".to_vec(),
            ),
            ("textures/my_hair", "ktx2", ktx2),
        ],
    );
    tree.order("tex\n");
    let store = tree.open_real();
    let model = store.load_model("OSAKA").expect("OSAKA");
    let material = model.materials.iter().find(|m| m.name == "maruKage_m0").expect("material");
    assert_eq!(material.texture_name.as_deref(), Some("my_hair"));
    let record = model.textures.iter().find(|r| r.name == material.source_resource).expect("record");
    assert_eq!((record.logical.as_deref(), record.filename.as_str()), (Some("my_hair"), "my_hair.tga"));
    assert_eq!(model.textures.len(), self::store().load_model("OSAKA").expect("OSAKA").textures.len() + 1);
    assert!(store.load_texture("my_hair").is_ok());
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn mesh_patch_replaces_hair_mesh_and_reindexes() {
    for suffix in ["", "_v2"] {
        let before = store().load_model("OSAKA").expect("OSAKA");
        let mut after = before.clone();
        let patch = hair_patch(2, suffix);
        apply_mesh_patch(&mut after, &patch).expect("apply");
        validate_model(&after).expect("valid");
        assert_consistent(&after);

        let old = resolved(&before, HAIR_MESH);
        let new = resolved(&after, HAIR_MESH);
        assert_eq!(old.len(), new.len());
        for ((old_material, old_geometry), (new_material, new_geometry)) in old.iter().zip(&new) {
            assert_eq!(new_geometry.vertex_count, old_geometry.vertex_count * 2);
            assert_eq!(new_geometry.index_bytes, old_geometry.index_bytes);
            assert_eq!(new_material.name, format!("{}{suffix}", old_material.name));
        }
        // Every other mesh still resolves to the same material and geometry values.
        for mesh in before.meshes.iter().filter(|m| m.name != HAIR_MESH) {
            assert_eq!(resolved(&before, &mesh.name), resolved(&after, &mesh.name), "{}", mesh.name);
        }
        assert_eq!(before.meshes.len(), after.meshes.len());
        // The replaced submeshes' old geometries (and renamed materials) are dropped, not left behind.
        assert_eq!(after.geometries.len(), before.geometries.len());
        assert_eq!(after.materials.len(), before.materials.len());
        assert_eq!((&before.nodes, &before.transforms, &before.roots), (&after.nodes, &after.transforms, &after.roots));
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn patch_with_more_vertices_than_base_is_accepted() {
    let tree = Tree::new("patch-bigger");
    install_files(&tree, "hair", &[("models/OSAKA.meshes", "glb", hair_patch_glb(&osaka_glb(), 3, ""))]);
    tree.order("hair\n");
    let store = tree.open_real();
    assert!(store.warnings().is_empty(), "{:?}", store.warnings());
    let base = self::store().load_model("OSAKA").expect("base");
    let model = store.load_model("OSAKA").expect("patched");
    let old: u32 = resolved(&base, HAIR_MESH).iter().map(|(_, g)| g.vertex_count).sum();
    let new: u32 = resolved(&model, HAIR_MESH).iter().map(|(_, g)| g.vertex_count).sum();
    assert_eq!(new, old * 3);
    assert_consistent(&model);
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn mesh_patch_unknown_bone_is_error() {
    let mut base = store().load_model("OSAKA").expect("OSAKA");
    let before = base.clone();
    let mut patch = hair_patch(1, "");
    // Rename one joint everywhere in the patch (its skeleton and every palette that names it), so the patch is valid
    // on its own and only the check against the base model's joints can refuse it.
    let joint = patch.materials.iter().find_map(|m| m.bone_names.first().cloned()).expect("a skinned material");
    for material in &mut patch.materials {
        for bone in material.bone_names.iter_mut().filter(|bone| **bone == joint) {
            *bone = "noSuchBone".to_owned();
        }
    }
    for transform in patch.transforms.iter_mut().filter(|t| t.name == joint) {
        transform.name = "noSuchBone".to_owned();
    }
    validate_model(&patch).expect("the patch is valid on its own");
    let error = contract(apply_mesh_patch(&mut base, &patch).expect_err("unknown bone"));
    assert!(error.contains("noSuchBone") && error.contains("is not a skin joint of OSAKA"), "{error}");
    assert_eq!(base, before, "a refused patch must not change the model");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn mesh_patch_over_28_joints_is_error() {
    let mut base = store().load_model("OSAKA").expect("OSAKA");
    let before = base.clone();
    let mut patch = hair_patch(1, "");
    let joints: Vec<String> =
        base.transforms.iter().filter(|t| t.bind_tail.is_some()).map(|t| t.name.clone()).take(29).collect();
    assert_eq!(joints.len(), 29);
    for material in patch.materials.iter_mut().filter(|m| !m.bone_names.is_empty()) {
        material.bone_names = joints.clone();
    }
    let error = contract(apply_mesh_patch(&mut base, &patch).expect_err("29 joints"));
    assert!(error.contains("28") && error.contains("29"), "{error}");
    assert_eq!(base, before);
    // validate_model alone also refuses the merged result of a model that carries them.
    assert!(validate_model(&patch).is_err());
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn mesh_patch_cloth_index_out_of_range_is_error() {
    let mut base = store().load_model("DYNAMICSCLOTHPINK").expect("cloth model");
    let before = base.clone();
    let mut patch = before.clone();
    let vertices = patch.geometries.iter().map(|g| g.vertex_count).max().expect("geometry");
    let target = patch
        .materials
        .iter_mut()
        .filter_map(|m| m.cloth.as_mut())
        .flat_map(|cloth| cloth.groups.iter_mut().flatten())
        .next()
        .expect("cloth target");
    *target = vertices;
    let error = contract(apply_mesh_patch(&mut base, &patch).expect_err("cloth index"));
    assert!(error.contains("cloth"), "{error}");
    assert_eq!(base, before);
    assert!(validate_model(&patch).is_err());
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn mesh_patch_naming_a_mesh_the_base_lacks_is_error() {
    let mut base = store().load_model("OSAKA").expect("OSAKA");
    let mut patch = hair_patch(1, "");
    patch.meshes[0].name = "brandNewShape".to_owned();
    let error = contract(apply_mesh_patch(&mut base, &patch).expect_err("new mesh"));
    assert!(error.contains("brandNewShape"), "{error}");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn mesh_patch_material_clashing_with_a_shared_base_material_is_error() {
    // The bracelet material is shared by two meshes: replacing one mesh with a same-named but different
    // material would leave two materials with one name.
    let mut base = store().load_model("OSAKA").expect("OSAKA");
    let mut patch = base.clone();
    patch.meshes.retain(|m| m.name == "etonaBraceletLShape");
    let material = patch.meshes[0].submeshes[0].material_index;
    patch.materials[material].rgba = [0.0, 0.0, 0.0, 1.0];
    let error = contract(apply_mesh_patch(&mut base, &patch).expect_err("clash"));
    assert!(error.contains("etonaBracelet_m3"), "{error}");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn merged_osaka_missing_hair_guide_is_error() {
    assert_eq!(HAIR_NAMES.len(), 16);
    let osaka = store().load_model("OSAKA").expect("OSAKA");
    validate_osaka_model(&osaka).expect("base OSAKA satisfies the contract");
    for required in ["osakaRoot", "DynamicsBone", "hairBackRBe"] {
        let mut broken = osaka.clone();
        for node in broken.nodes.iter_mut().filter(|node| node.name == required) {
            node.name = format!("{required}Renamed");
        }
        let error = contract(validate_osaka_model(&broken).expect_err(required));
        assert!(error.contains(required) && error.contains("OSAKA"), "{required}: {error}");
    }

    // A mod that replaces the whole model and drops a guide is refused by the loader.
    let tree = Tree::new("patch-openosaka-guide");
    install_files(
        &tree,
        "bad",
        &[("models/OSAKA", "glb", rename_node_glb(&osaka_glb(), "hairBackRBe", "hairBackRBx"))],
    );
    tree.order("bad\n");
    let error = contract(tree.open_real().load_model("OSAKA").expect_err("missing guide"));
    assert!(error.contains("hairBackRBe") && error.contains("OSAKA"), "{error}");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn validate_model_checks_indices_bones_and_palette() {
    let osaka = store().load_model("OSAKA").expect("OSAKA");

    let mut model = osaka.clone();
    model.meshes[0].submeshes[0].geometry_index = model.geometries.len();
    assert!(validate_model(&model).is_err(), "geometry index out of range");

    let mut model = osaka.clone();
    model.meshes[0].submeshes[0].material_index = model.materials.len();
    assert!(validate_model(&model).is_err(), "material index out of range");

    let mut model = osaka.clone();
    let skinned = model.materials.iter_mut().find(|m| !m.bone_names.is_empty()).expect("skinned material");
    skinned.bone_names.push("noSuchBone".to_owned());
    let error = contract(validate_model(&model).expect_err("unknown bone"));
    assert!(error.contains("noSuchBone"), "{error}");

    // Garments bind OSAKA's skeleton: their bones are not transforms of their own model.
    let garment = store().load_model("CLOTH").expect("CLOTH");
    assert!(garment.materials.iter().any(|m| !m.bone_names.is_empty()));
    validate_model(&garment).expect("external bones of a garment are accepted");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn layers_apply_in_order() {
    let toml = |alpha: &str| format!("[[material]]\nname = \"maruKage_m0\"\nalpha = {alpha}\n").into_bytes();
    let alpha_of = |store: &ContentStore| {
        let model = store.load_model("OSAKA").expect("OSAKA");
        model.materials.iter().find(|m| m.name == "maruKage_m0").expect("material").rgba[3]
    };

    let tree = Tree::new("patch-order");
    install_files(&tree, "a", &[("models/OSAKA.materials", "toml", toml("0.25"))]);
    install_files(&tree, "b", &[("models/OSAKA.materials", "toml", toml("0.75"))]);
    tree.order("a\nb\n");
    assert_eq!(alpha_of(&tree.open_real()), 0.75, "the last layer of order.txt wins");
    tree.order("b\na\n");
    assert_eq!(alpha_of(&tree.open_real()), 0.25);
    tree.order("a\n");
    assert_eq!(alpha_of(&tree.open_real()), 0.25);

    // Within one layer the meshes patch applies before the materials patch, so the latter can name what the
    // former brought in.
    let hair = "item020_osakaE2_osaka2003E_hairOutside_m6_v2";
    let retint = format!("[[material]]\nname = \"{hair}\"\nalpha = 0.5\n").into_bytes();
    let tree = Tree::new("patch-order-within");
    install_files(
        &tree,
        "hair",
        &[
            ("models/OSAKA.meshes", "glb", hair_patch_glb(&osaka_glb(), 1, "_v2")),
            ("models/OSAKA.materials", "toml", retint.clone()),
        ],
    );
    tree.order("hair\n");
    let model = tree.open_real().load_model("OSAKA").expect("same layer");
    assert_eq!(model.materials.iter().find(|m| m.name == hair).expect("new material").rgba[3], 0.5);

    // An earlier layer cannot name a material a later layer brings in.
    let tree = Tree::new("patch-order-across");
    install_files(&tree, "retint", &[("models/OSAKA.materials", "toml", retint)]);
    install_files(&tree, "hair", &[("models/OSAKA.meshes", "glb", hair_patch_glb(&osaka_glb(), 1, "_v2"))]);
    tree.order("retint\nhair\n");
    let error = contract(tree.open_real().load_model("OSAKA").expect_err("too early"));
    assert!(error.contains("`retint`") && error.contains(hair), "{error}");
    tree.order("hair\nretint\n");
    assert!(tree.open_real().load_model("OSAKA").is_ok());
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn patches_below_a_full_model_replacement_are_ignored() {
    let alpha = |store: &ContentStore| {
        let model = store.load_model("OSAKA").expect("OSAKA");
        let alpha = model.materials.iter().find(|m| m.name == "maruKage_m0").expect("material").rgba[3];
        (alpha, model.meshes.iter().any(|m| m.name == HAIR_MESH))
    };
    let retint = || b"[[material]]\nname = \"maruKage_m0\"\nalpha = 0.25\n".to_vec();
    let replacement = || rename_mesh_glb(&osaka_glb(), HAIR_MESH, "renamedHairShape");

    // `a` patches the hair mesh and a material; `b` replaces the whole model with one that renames the mesh: `a`'s
    // patches no longer apply to anything, and the load succeeds.
    let tree = Tree::new("patch-below-replacement");
    install_files(
        &tree,
        "a",
        &[
            ("models/OSAKA.meshes", "glb", hair_patch_glb(&osaka_glb(), 2, "")),
            ("models/OSAKA.materials", "toml", retint()),
        ],
    );
    install_files(&tree, "b", &[("models/OSAKA", "glb", replacement())]);
    tree.order("a\nb\n");
    let store = tree.open_real();
    assert_eq!(alpha(&store), (1.0, false), "a's patches are below b's replacement");
    let model = store.load_model("OSAKA").expect("load");
    assert!(model.meshes.iter().any(|m| m.name == "renamedHairShape"));

    // The reverse order: the patches sit above the replacement and apply on top of it.
    tree.order("b\na\n");
    let error = contract(tree.open_real().load_model("OSAKA").expect_err("hair mesh is gone from b's model"));
    assert!(error.contains("mod `a`") && error.contains(HAIR_MESH), "{error}");

    // `a` replaces the model, `b` patches it.
    let tree = Tree::new("patch-above-replacement");
    install_files(&tree, "a", &[("models/OSAKA", "glb", osaka_glb())]);
    install_files(&tree, "b", &[("models/OSAKA.materials", "toml", retint())]);
    tree.order("a\nb\n");
    assert_eq!(alpha(&tree.open_real()), (0.25, true));

    // A patch in the same layer as the replacement applies on top of it.
    let tree = Tree::new("patch-same-layer");
    install_files(&tree, "ab", &[("models/OSAKA", "glb", replacement()), ("models/OSAKA.materials", "toml", retint())]);
    tree.order("ab\n");
    assert_eq!(alpha(&tree.open_real()), (0.25, false));
}
