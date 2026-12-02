//! Material and mesh patches and the layer order, applied to the imported OSAKA model.

use crate::support::{HAIR_MESH, Tree, base_content, hair_patch_glb, install_files, rename_mesh_glb, rename_node_glb};
use openosaka_content::contract::{HAIR_NAMES, validate_model, validate_osaka_model};
use openosaka_content::model::decode_glb_model;
use openosaka_content::patch::{apply_material_patch, apply_mesh_patch};
use openosaka_content::{ContentError, ContentStore, GeometryDef, MaterialDef, ModelAsset};
use std::sync::LazyLock;

static OSAKA: LazyLock<ModelAsset> = LazyLock::new(|| store().load_model("OSAKA").expect("OSAKA"));
static OSAKA_GLB: LazyLock<Vec<u8>> = LazyLock::new(|| store().read_bytes("models/OSAKA", "glb").expect("OSAKA glb"));

fn store() -> ContentStore {
    ContentStore::open(base_content()).expect("open base content")
}

fn osaka_glb() -> Vec<u8> {
    OSAKA_GLB.clone()
}

fn contract(error: ContentError) -> String {
    match error {
        ContentError::Contract(message) => message,
        layer @ ContentError::Layer { .. } if matches!(&layer, ContentError::Layer { source, .. } if matches!(source.as_ref(), ContentError::Contract(_))) => {
            layer.to_string()
        }
        other => panic!("expected a contract error, got {other:?}"),
    }
}

/// The submesh targets of `model`, resolved to `(material, geometry)` values rather than indices.
fn resolved(model: &ModelAsset, mesh: &str) -> Vec<(MaterialDef, GeometryDef)> {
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

/// The colour a patched material has, from its colour before the patch.
type Recolor = fn([f32; 4]) -> [f32; 4];

/// A way to break a model.
type Damage = fn(&mut ModelAsset);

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

/// A material patch gives `maruKage_m0` the colour `expected` computes from its old one and changes nothing else.
fn check_material_patch(case: &str, toml: &str, expected: Recolor) {
    let before = OSAKA.clone();
    let mut after = before.clone();
    apply_material_patch(&mut after, toml).expect(case);

    let mut changed = 0;
    for (old, new) in before.materials.iter().zip(&after.materials) {
        if old.name == "maruKage_m0" {
            changed += 1;
            let mut want = old.clone();
            want.rgba = expected(old.rgba);
            assert_eq!(*new, want, "{case}: only rgba may change");
        } else {
            assert_eq!(old, new, "{case}: {}", old.name);
        }
    }
    assert!(changed > 0, "{case}: the material exists");
    assert_eq!((&before.meshes, &before.geometries), (&after.meshes, &after.geometries), "{case}");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn material_patch_changes_only_the_named_material() {
    const CASES: &[(&str, &str, Recolor)] = &[
        ("rgba", "[[material]]\nname = \"maruKage_m0\"\nrgba = [0.25, 0.5, 0.75, 1.0]\n", |_| [0.25, 0.5, 0.75, 1.0]),
        ("alpha is the blend channel", "[[material]]\nname = \"maruKage_m0\"\nalpha = 0.5\n", |old| {
            [old[0], old[1], old[2], 0.5]
        }),
    ];
    for (case, toml, expected) in CASES {
        check_material_patch(case, toml, *expected);
    }
}

/// A refused material patch is a contract or format error that mentions `mention` and leaves the model alone.
fn check_material_patch_refused(case: &str, toml: &str, mention: &str) {
    let mut model = OSAKA.clone();
    let before = model.clone();
    let error = apply_material_patch(&mut model, toml).expect_err(case);
    assert!(matches!(error, ContentError::Contract(_) | ContentError::Format(_)), "{case}: {error}");
    assert!(error.to_string().contains(mention), "{case}: {error}");
    assert_eq!(model, before, "{case}: a refused patch must not change the model");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn material_patch_bad_names_keys_and_values_are_errors() {
    const CASES: &[(&str, &str, &str)] = &[
        ("unknown material", "[[material]]\nname = \"noSuchMaterial\"\nalpha = 0.5\n", "noSuchMaterial"),
        ("unknown key", "[[material]]\nname = \"maruKage_m0\"\ntransparency = 0.5\n", "transparency"),
        ("unknown table", "[[mesh]]\nname = \"maruKage_m0\"\n", "mesh"),
        ("missing name", "[[material]]\nalpha = 0.5\n", "name"),
        ("alpha above one", "[[material]]\nname = \"maruKage_m0\"\nalpha = 1.5\n", "alpha 1.5"),
        ("rgba alpha below zero", "[[material]]\nname = \"maruKage_m0\"\nrgba = [1.0, 1.0, 1.0, -0.5]\n", "rgba"),
        ("rgba of three", "[[material]]\nname = \"maruKage_m0\"\nrgba = [1.0, 1.0, 1.0]\n", "rgba"),
        ("nan", "[[material]]\nname = \"maruKage_m0\"\nrgba = [nan, 1.0, 1.0, 1.0]\n", "rgba"),
        (
            "texture outside textures/",
            "[[material]]\nname = \"maruKage_m0\"\ntexture = \"ui/splash\"\n",
            "textures/<name>",
        ),
        ("not toml", "[[material\n", "materials patch"),
    ];
    for (case, toml, mention) in CASES {
        check_material_patch_refused(case, toml, mention);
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
    let base = OSAKA.clone();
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
    let error = tree.open_real().load_model("OSAKA").expect_err("missing texture");
    assert!(
        matches!(&error, ContentError::Layer { source, .. } if matches!(source.as_ref(), ContentError::Missing(_)))
    );
    assert!(error.to_string().contains("NO_SUCH") && error.to_string().contains("`tex`"), "{error}");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn patch_failures_preserve_the_underlying_error_kind() {
    let tree = Tree::new("patch-error-kind");
    install_files(&tree, "bad", &[("models/OSAKA.materials", "toml", vec![0xff])]);
    tree.order("bad");
    let store = tree.open_real();
    let error = store.load_model("OSAKA").expect_err("invalid patch encoding");
    assert!(matches!(error, ContentError::Layer { source, .. } if matches!(*source, ContentError::Format(_))));
    std::fs::remove_file(tree.built("bad").join("models/OSAKA.materials.toml")).expect("remove patch");
    let error = store.load_model("OSAKA").expect_err("missing patch file");
    assert!(matches!(error, ContentError::Layer { source, .. } if matches!(*source, ContentError::Io(_))));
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
    assert_eq!(model.textures.len(), OSAKA.textures.len() + 1);
    assert!(store.load_texture("my_hair").is_ok());
}

/// A hair mesh patch with `factor` times the base's vertices and `suffix` on its materials replaces the base's hair
/// mesh, reindexes, keeps every other mesh, and loads the same through a mod layer.
fn check_hair_patch(factor: usize, suffix: &str) {
    let case = format!("factor {factor}, suffix {suffix:?}");
    let before = OSAKA.clone();
    let mut after = before.clone();
    apply_mesh_patch(&mut after, &hair_patch(factor, suffix)).expect(&case);
    validate_model(&after).expect(&case);
    assert_consistent(&after);

    let old = resolved(&before, HAIR_MESH);
    let new = resolved(&after, HAIR_MESH);
    assert_eq!(old.len(), new.len(), "{case}");
    for ((old_material, old_geometry), (new_material, new_geometry)) in old.iter().zip(&new) {
        assert_eq!(new_geometry.vertex_count, old_geometry.vertex_count * factor as u32, "{case}");
        assert_eq!(new_geometry.index_bytes, old_geometry.index_bytes, "{case}");
        assert_eq!(new_material.name, format!("{}{suffix}", old_material.name), "{case}");
    }
    // Every other mesh still resolves to the same material and geometry values.
    for mesh in before.meshes.iter().filter(|m| m.name != HAIR_MESH) {
        assert_eq!(resolved(&before, &mesh.name), resolved(&after, &mesh.name), "{case}: {}", mesh.name);
    }
    assert_eq!(before.meshes.len(), after.meshes.len(), "{case}");
    // The replaced submeshes' old geometries (and renamed materials) are dropped, not left behind.
    assert_eq!(after.geometries.len(), before.geometries.len(), "{case}");
    assert_eq!(after.materials.len(), before.materials.len(), "{case}");
    assert_eq!((&before.nodes, &before.transforms, &before.roots), (&after.nodes, &after.transforms, &after.roots));

    let tree = Tree::new(&format!("patch-hair-{factor}{suffix}"));
    install_files(&tree, "hair", &[("models/OSAKA.meshes", "glb", hair_patch_glb(&osaka_glb(), factor, suffix))]);
    tree.order("hair\n");
    let layered = tree.open_real();
    assert!(layered.warnings().is_empty(), "{case}: {:?}", layered.warnings());
    assert_eq!(layered.load_model("OSAKA").expect(&case), after, "{case}: a mod layer patches alike");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn mesh_patch_replaces_hair_mesh_and_reindexes() {
    const CASES: &[(usize, &str)] = &[(2, ""), (2, "_v2"), (3, "")];
    for (factor, suffix) in CASES {
        check_hair_patch(*factor, suffix);
    }
}

/// What a mesh patch must refuse: it names the base model, builds the patch from it, and says what the error mentions.
struct Refusal {
    case: &'static str,
    base: &'static str,
    patch: fn(&ModelAsset) -> ModelAsset,
    /// Whether `validate_model` accepts the patch on its own: only the check against the base refuses it.
    valid_alone: bool,
    mentions: &'static [&'static str],
}

/// A joint renamed everywhere in the patch (its skeleton and every palette that names it).
fn unknown_bone_patch(_: &ModelAsset) -> ModelAsset {
    let mut patch = hair_patch(1, "");
    let joint = patch.materials.iter().find_map(|m| m.bone_names.first().cloned()).expect("a skinned material");
    for material in &mut patch.materials {
        for bone in material.bone_names.iter_mut().filter(|bone| **bone == joint) {
            *bone = "noSuchBone".to_owned();
        }
    }
    for transform in patch.transforms.iter_mut().filter(|t| t.name == joint) {
        transform.name = "noSuchBone".to_owned();
    }
    patch
}

/// Every skinned material of the patch binds 29 of the base's joints.
fn too_many_joints_patch(base: &ModelAsset) -> ModelAsset {
    let mut patch = hair_patch(1, "");
    let joints: Vec<String> =
        base.transforms.iter().filter(|t| t.bind_tail.is_some()).map(|t| t.name.clone()).take(29).collect();
    assert_eq!(joints.len(), 29);
    for material in patch.materials.iter_mut().filter(|m| !m.bone_names.is_empty()) {
        material.bone_names = joints.clone();
    }
    patch
}

/// A cloth group pointing past the last vertex.
fn cloth_index_patch(base: &ModelAsset) -> ModelAsset {
    let mut patch = base.clone();
    let vertices = patch.geometries.iter().map(|g| g.vertex_count).max().expect("geometry");
    let target = patch
        .materials
        .iter_mut()
        .filter_map(|m| m.cloth.as_mut())
        .flat_map(|cloth| cloth.groups.iter_mut().flatten())
        .next()
        .expect("cloth target");
    *target = vertices;
    patch
}

fn new_mesh_patch(_: &ModelAsset) -> ModelAsset {
    let mut patch = hair_patch(1, "");
    patch.meshes[0].name = "brandNewShape".to_owned();
    patch
}

/// The bracelet material is shared by two meshes: replacing one mesh with a same-named but different material would
/// leave two materials with one name.
fn shared_material_clash_patch(base: &ModelAsset) -> ModelAsset {
    let mut patch = base.clone();
    patch.meshes.retain(|m| m.name == "etonaBraceletLShape");
    let material = patch.meshes[0].submeshes[0].material_index;
    patch.materials[material].rgba = [0.0, 0.0, 0.0, 1.0];
    patch
}

fn check_mesh_patch_refused(refusal: &Refusal) {
    let Refusal { case, base, patch, valid_alone, mentions } = refusal;
    let mut base = store().load_model(base).expect(case);
    let before = base.clone();
    let patch = patch(&base);
    assert_eq!(validate_model(&patch).is_ok(), *valid_alone, "{case}: the patch on its own");
    let error = contract(apply_mesh_patch(&mut base, &patch).expect_err(case));
    for mention in *mentions {
        assert!(error.contains(mention), "{case}: {error}");
    }
    assert_eq!(base, before, "{case}: a refused patch must not change the model");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn mesh_patch_the_base_cannot_take_is_an_error() {
    const CASES: &[Refusal] = &[
        Refusal {
            case: "unknown bone",
            base: "OSAKA",
            patch: unknown_bone_patch,
            valid_alone: true,
            mentions: &["noSuchBone", "is not a skin joint of OSAKA"],
        },
        Refusal {
            case: "over 28 joints",
            base: "OSAKA",
            patch: too_many_joints_patch,
            valid_alone: false,
            mentions: &["28", "29"],
        },
        Refusal {
            case: "cloth index out of range",
            base: "DYNAMICSCLOTHPINK",
            patch: cloth_index_patch,
            valid_alone: false,
            mentions: &["cloth"],
        },
        Refusal {
            case: "a mesh the base lacks",
            base: "OSAKA",
            patch: new_mesh_patch,
            valid_alone: true,
            mentions: &["brandNewShape"],
        },
        Refusal {
            case: "material clashing with a shared base material",
            base: "OSAKA",
            patch: shared_material_clash_patch,
            valid_alone: true,
            mentions: &["etonaBracelet_m3"],
        },
    ];
    for refusal in CASES {
        check_mesh_patch_refused(refusal);
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn merged_osaka_missing_hair_guide_is_error() {
    assert_eq!(HAIR_NAMES.len(), 16);
    let osaka = OSAKA.clone();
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

/// `validate_model` refuses `OSAKA` after `damage`, with an error that mentions `mention`.
fn check_model_refused(case: &str, damage: Damage, mention: &str) {
    let mut model = OSAKA.clone();
    damage(&mut model);
    let error = validate_model(&model).expect_err(case);
    assert!(error.to_string().contains(mention), "{case}: {error}");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn validate_model_checks_indices_and_bones() {
    const CASES: &[(&str, Damage, &str)] = &[
        (
            "geometry index out of range",
            |model| model.meshes[0].submeshes[0].geometry_index = model.geometries.len(),
            "geometry index",
        ),
        (
            "material index out of range",
            |model| model.meshes[0].submeshes[0].material_index = model.materials.len(),
            "material index",
        ),
        (
            "unknown bone in a palette",
            |model| {
                let skinned = model.materials.iter_mut().find(|m| !m.bone_names.is_empty()).expect("skinned material");
                skinned.bone_names.push("noSuchBone".to_owned());
            },
            "noSuchBone",
        ),
    ];
    for (case, damage, mention) in CASES {
        check_model_refused(case, *damage, mention);
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_garment_binds_the_bones_of_osakas_skeleton() {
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
