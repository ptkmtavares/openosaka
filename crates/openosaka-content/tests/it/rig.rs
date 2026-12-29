//! Rig patches on a synthetic skinned model, with the skinned positions checked by their own arithmetic.

use openosaka_content::contract::validate_model;
use openosaka_content::patch::{RigPatch, apply_mesh_patch, apply_rig_patch};
use openosaka_content::{
    GeometryDef, MaterialDef, MeshDef, ModelAsset, NodeReference, PrimitiveMode, SceneNode, ShaderKind, SubmeshDef,
    TransformNode,
};
use std::fmt::Write as _;

type Point = [f32; 3];

/// `(name, parent, position, angle about Z, scale, joint)` of a transform, which scales, then turns, then moves.
type Row = (&'static str, Option<usize>, Point, f32, Point, bool);

/// `osakaRoot` and the node above it stay put, as the game places them.
const SKELETON: [Row; 9] = [
    ("osaka2002", None, [0.0, 0.0, 0.0], 0.0, [1.0, 1.0, 1.0], false),
    ("osakaRoot", Some(0), [0.0, 0.0, 0.0], 0.0, [1.0, 1.0, 1.0], false),
    ("hips", Some(1), [0.2, 1.0, -0.1], 0.5, [2.0, 1.5, 1.0], true),
    ("arm", Some(2), [1.0, 0.0, 0.0], -0.4, [1.0, 2.0, 0.5], true),
    ("hand", Some(3), [0.5, 0.1, 0.0], 0.3, [1.0, 1.0, 1.0], true),
    ("leg", Some(1), [-0.6, 0.2, 0.0], -0.2, [1.0, 1.0, 1.0], true),
    ("hat", Some(2), [0.0, 2.0, 0.0], 0.0, [0.5, 0.5, 0.5], false),
    ("body", Some(0), [0.0, 0.0, 0.0], 0.0, [1.0, 1.0, 1.0], false),
    ("plume", Some(6), [0.3, 0.5, 0.0], 0.2, [1.0, 1.0, 1.0], true),
];
/// The joints of the body: `plume` is one too, but the hat, which is none, carries it.
const JOINTS: [&str; 4] = ["hips", "arm", "hand", "leg"];
const VERTICES: [Point; 3] = [[0.0, 0.0, 0.0], [1.5, -0.5, 0.25], [-2.0, 3.0, 1.0]];

/// The local transform of a node, from its nine scalars (these tests only turn about Z).
fn up(scalars: &[f32; 9], p: Point) -> Point {
    let [tx, ty, tz, rx, ry, rz, sx, sy, sz] = *scalars;
    assert_eq!([rx, ry], [0.0, 0.0]);
    let (sin, cos) = rz.sin_cos();
    let [x, y, z] = [p[0] * sx, p[1] * sy, p[2] * sz];
    [x * cos - y * sin + tx, x * sin + y * cos + ty, z + tz]
}

fn down(scalars: &[f32; 9], p: Point) -> Point {
    let [tx, ty, tz, _, _, rz, sx, sy, sz] = *scalars;
    let (sin, cos) = rz.sin_cos();
    let [x, y, z] = [p[0] - tx, p[1] - ty, p[2] - tz];
    [(x * cos + y * sin) / sx, (y * cos - x * sin) / sy, z / sz]
}

fn node_index(model: &ModelAsset, name: &str) -> usize {
    model.nodes.iter().position(|node| node.name == name).expect(name)
}

fn transform_of<'a>(model: &'a ModelAsset, name: &str) -> &'a TransformNode {
    match model.nodes[node_index(model, name)].reference {
        NodeReference::Transform(index) => &model.transforms[index],
        NodeReference::Mesh(_) => panic!("{name} is a mesh"),
    }
}

/// The nodes from `name` up to its root.
fn chain(model: &ModelAsset, name: &str) -> Vec<[f32; 9]> {
    std::iter::successors(Some(node_index(model, name)), |&at| model.nodes[at].parent)
        .filter_map(|at| match model.nodes[at].reference {
            NodeReference::Transform(index) => Some(model.transforms[index].scalars),
            NodeReference::Mesh(_) => None,
        })
        .collect()
}

fn to_world(model: &ModelAsset, name: &str, p: Point) -> Point {
    chain(model, name).iter().fold(p, |p, scalars| up(scalars, p))
}

/// The inverse bind of `name` at the model's rest, as the twelve values of `bind_tail`: three rows `[a0 a1 a2 c]`.
fn inverse_rest(model: &ModelAsset, name: &str) -> [f32; 12] {
    let chain = chain(model, name);
    let inverse = |p: Point| chain.iter().rev().fold(p, |p, scalars| down(scalars, p));
    let c = inverse([0.0; 3]);
    let columns = [inverse([1.0, 0.0, 0.0]), inverse([0.0, 1.0, 0.0]), inverse([0.0, 0.0, 1.0])];
    std::array::from_fn(|i| if i % 4 == 3 { c[i / 4] } else { columns[i % 4][i / 4] - c[i / 4] })
}

/// Where the vertex `v`, weighted wholly to the joint `name`, is at rest.
fn skinned(model: &ModelAsset, name: &str, v: Point) -> Point {
    let tail = transform_of(model, name).bind_tail.expect(name);
    let local = std::array::from_fn(|row| {
        let [a, b, c, d] = [tail[row * 4], tail[row * 4 + 1], tail[row * 4 + 2], tail[row * 4 + 3]];
        a * v[0] + b * v[1] + c * v[2] + d
    });
    to_world(model, name, local)
}

#[track_caller]
fn assert_close(got: Point, want: Point, case: &str) {
    assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4), "{case}: {got:?} != {want:?}");
}

fn mesh_node(name: &str, parent: usize, mesh: usize) -> SceneNode {
    SceneNode {
        name: name.into(),
        attribute: 2,
        parent: Some(parent),
        children: Vec::new(),
        reference: NodeReference::Mesh(mesh),
    }
}

fn material(name: &str, bones: &[&str]) -> MaterialDef {
    MaterialDef {
        name: name.into(),
        shader: ShaderKind::Skinned,
        source_type: 4,
        resource: "__NOTEX__".into(),
        source_resource: "__NOTEX__".into(),
        rgba: [1.0; 4],
        extra: None,
        bone_names: bones.iter().map(|&bone| bone.to_owned()).collect(),
        cloth: None,
        texture_name: None,
        effect: None,
        maps: Vec::new(),
    }
}

/// A model with one skinned mesh `name` of one triangle, weighted to `bones`, and no nodes.
fn mesh_only(model: &str, name: &str, bones: &[&str]) -> ModelAsset {
    ModelAsset {
        name: model.into(),
        nodes: Vec::new(),
        transforms: Vec::new(),
        materials: vec![material(&format!("{name}_m"), bones)],
        geometries: vec![GeometryDef {
            name: format!("{name}_0"),
            vertex_count: 3,
            vertex_bytes: vec![0; 3 * 56],
            index_bytes: [0u16, 1, 2].iter().flat_map(|i| i.to_le_bytes()).collect(),
            index_count: 3,
            mode: PrimitiveMode::Triangles,
            stride: 56,
            mask: 0,
        }],
        meshes: vec![MeshDef {
            name: name.into(),
            submeshes: vec![SubmeshDef {
                material: format!("{name}_m"),
                geometry: format!("{name}_0"),
                material_index: 0,
                geometry_index: 0,
            }],
        }],
        textures: Vec::new(),
        roots: Vec::new(),
        physics: None,
        lights: Vec::new(),
    }
}

/// The skeleton above, its joints bound at rest, with the skinned mesh `bodyShape` under `body`.
fn model() -> ModelAsset {
    let mut model = mesh_only("TEST", "bodyShape", &JOINTS);
    for (index, &(name, parent, position, angle, scale, joint)) in SKELETON.iter().enumerate() {
        let scalars = [position[0], position[1], position[2], 0.0, 0.0, angle, scale[0], scale[1], scale[2]];
        model.transforms.push(TransformNode { name: name.into(), attribute: 1, scalars, bind_tail: None });
        model.nodes.push(SceneNode {
            name: name.into(),
            attribute: if joint { 11 } else { 4 },
            parent,
            children: Vec::new(),
            reference: NodeReference::Transform(index),
        });
        match parent {
            Some(parent) => model.nodes[parent].children.push(index),
            None => model.roots.push(index),
        }
    }
    let body = node_index(&model, "body");
    let shape = model.nodes.len();
    model.nodes.push(mesh_node("bodyShape", body, 0));
    model.nodes[body].children.push(shape);
    for (name, ..) in SKELETON.into_iter().filter(|&(.., joint)| joint) {
        let tail = inverse_rest(&model, name);
        let index = node_index(&model, name);
        model.transforms[index].bind_tail = Some(tail);
    }
    model
}

#[test]
fn a_moved_joint_keeps_the_skin_bound_to_it_and_below_it() {
    let before = model();
    for name in JOINTS {
        for v in VERTICES {
            assert_close(skinned(&before, name, v), v, "the synthetic model binds at rest");
        }
    }
    let rig = RigPatch::parse(
        "[[node]]\nname = \"arm\"\nposition = [2.0, -1.0, 0.5]\nrotation = [0.0, 0.0, 1.1]\nscale = [0.5, 3.0, 2.0]\n\
         [[node]]\nname = \"hat\"\nposition = [0.0, 3.0, 0.0]\nhidden = true\n\
         [[node]]\nname = \"body\"\nhidden = false\n",
    )
    .expect("rig");
    let mut after = before.clone();
    let moved = apply_rig_patch(&mut after, &rig).expect("apply");
    assert_eq!(moved, ["arm", "hat"]);

    for name in JOINTS {
        for v in VERTICES {
            assert_close(skinned(&after, name, v), v, name);
        }
    }
    // The joints under the moved one moved with it; only their binds keep the skin where it was.
    assert!(to_world(&after, "hand", [0.0; 3]) != to_world(&before, "hand", [0.0; 3]));
    assert!(to_world(&after, "hat", [0.0; 3]) != to_world(&before, "hat", [0.0; 3]), "rigid parts move");
    for untouched in ["hips", "leg"] {
        assert_eq!(transform_of(&after, untouched), transform_of(&before, untouched), "{untouched}");
    }
    assert_eq!(transform_of(&after, "arm").scalars, [2.0, -1.0, 0.5, 0.0, 0.0, 1.1, 0.5, 3.0, 2.0]);
    assert_eq!(transform_of(&after, "hat").attribute, 0, "hidden");
    assert_eq!(transform_of(&after, "body").attribute, 1);

    let shown = RigPatch::parse("[[node]]\nname = \"hat\"\nhidden = false\n").expect("rig");
    assert!(apply_rig_patch(&mut after, &shown).expect("apply").is_empty());
    assert_eq!(transform_of(&after, "hat").attribute, 1, "hidden = false shows it again");
}

#[test]
fn a_node_that_is_no_joint_takes_the_skin_of_the_joints_below_it_along() {
    let before = model();
    let hat =
        "[[node]]\nname = \"hat\"\nposition = [0.4, 1.0, 0.2]\nrotation = [0.0, 0.0, 0.7]\nscale = [2.0, 1.5, 1.0]\n";
    let arm = "[[node]]\nname = \"arm\"\nposition = [2.0, -1.0, 0.5]\n";
    let plume = "[[node]]\nname = \"plume\"\nposition = [1.0, 0.0, 0.0]\n";
    // The hat's parent did not move, so its skin goes from the hat's old place to its new one, whatever its joint does.
    for (case, rig) in [("the hat", hat.to_owned()), ("the hat, the plume and the arm", [hat, plume, arm].concat())] {
        let mut after = before.clone();
        apply_rig_patch(&mut after, &RigPatch::parse(&rig).expect("rig")).expect("apply");
        for v in VERTICES {
            let on_hat = chain(&before, "hat").iter().rev().fold(v, |p, scalars| down(scalars, p));
            assert_close(skinned(&after, "plume", v), to_world(&after, "hat", on_hat), case);
            for name in JOINTS {
                assert_close(skinned(&after, name, v), v, case);
            }
        }
    }
}

#[test]
fn a_new_joint_takes_weights_and_a_new_mesh_is_filled_by_the_mesh_patch() {
    let rig = RigPatch::parse(
        "[[joint]]\nname = \"tail\"\nparent = \"hips\"\nposition = [0.8, -1.5, 0.3]\nrotation = [0.0, 0.0, 0.7]\n\
         [[joint]]\nname = \"tailTip\"\nparent = \"tail\"\nposition = [0.0, -1.0, 0.0]\n\
         [[mesh]]\nname = \"tailShape\"\nhidden = true\n\
         [[mesh]]\nname = \"pinShape\"\nparent = \"tailTip\"\n",
    )
    .expect("rig");
    let mut model = model();
    assert!(apply_rig_patch(&mut model, &rig).expect("apply").is_empty());

    for name in ["tail", "tailTip"] {
        for v in VERTICES {
            assert_close(skinned(&model, name, v), v, name);
        }
    }
    assert!(rig.check_filled(&model).expect_err("no mesh patch yet").to_string().contains("tailShape"));

    let mut patch = mesh_only("TEST.meshes", "tailShape", &["tailTip", "tail", "hips"]);
    let mut pin = mesh_only("TEST.meshes", "pinShape", &["arm"]);
    patch.materials.append(&mut pin.materials);
    patch.geometries.append(&mut pin.geometries);
    let submesh = &mut pin.meshes[0].submeshes[0];
    (submesh.material_index, submesh.geometry_index) = (1, 1);
    patch.meshes.append(&mut pin.meshes);
    apply_mesh_patch(&mut model, &patch).expect("the mesh patch fills the declared meshes");
    rig.check_filled(&model).expect("filled");
    validate_model(&model).expect("the merged model holds the contract");

    // A mesh without a parent hangs beside the holder of the first skinned mesh, in a node of its own name.
    for (mesh, parent, attribute) in [("tailShape", "osaka2002", 0), ("pinShape", "tailTip", 1)] {
        let holder = node_index(&model, mesh);
        assert_eq!(model.nodes[model.nodes[holder].parent.expect(mesh)].name, parent, "{mesh}");
        assert_eq!(transform_of(&model, mesh).attribute, attribute, "{mesh}");
        let child = model.nodes[holder].children[0];
        let NodeReference::Mesh(index) = model.nodes[child].reference else { panic!("{mesh}: no mesh node") };
        assert_eq!(model.meshes[index].name, mesh);
        assert_eq!(model.meshes[index].submeshes.len(), 1, "{mesh}");
    }
}

fn many_joints() -> String {
    (0..1025).fold(String::new(), |mut text, index| {
        writeln!(text, "[[joint]]\nname = \"j{index}\"\nparent = \"hips\"\nposition = [0.0, 0.0, 0.0]").expect("fmt");
        text
    })
}

#[test]
fn a_rig_patch_that_does_not_fit_is_refused_and_changes_nothing() {
    let long = "x".repeat(257);
    let joint = |name: &str, parent: &str| {
        format!("[[joint]]\nname = \"{name}\"\nparent = \"{parent}\"\nposition = [0.0, 0.0, 0.0]\n")
    };
    let cases: Vec<(String, &str)> = vec![
        ("[[node]]\nname = \"wing\"\n".into(), "\"wing\" is not a node"),
        ("[[node]]\nname = \"bodyShape\"\nhidden = true\n".into(), "\"bodyShape\" is a mesh"),
        ("[[node]]\nname = \"osakaRoot\"\nposition = [0.0, 1.0, 0.0]\n".into(), "placed and scaled by the game"),
        ("[[node]]\nname = \"osaka2002\"\nscale = [2.0, 2.0, 2.0]\n".into(), "placed and scaled by the game"),
        ("[[node]]\nname = \"arm\"\nscale = [1.0, 0.0, 1.0]\n".into(), "not above zero"),
        ("[[node]]\nname = \"arm\"\nposition = [nan, 0.0, 0.0]\n".into(), "not finite"),
        ("[[node]]\nname = \"arm\"\n[[node]]\nname = \"arm\"\n".into(), "\"arm\" is listed twice"),
        ("[[node]]\nname = \"arm\"\nsize = 2\n".into(), "size"),
        ("[[bone]]\nname = \"arm\"\n".into(), "bone"),
        (joint("leg", "hips"), "\"leg\" is a name the model already has"),
        (joint("tail", "nothing"), "parent \"nothing\", which is not a node"),
        (joint("tail", "body"), "is no joint of the skin and is under none"),
        (joint("rootTrans", "hips"), "reserves"),
        (joint("__openosaka_tail", "hips"), "reserves"),
        (joint("", "hips"), "1 to 256 bytes"),
        (joint(&long, "hips"), "1 to 256 bytes"),
        (format!("{}{}", joint("tail", "hips"), joint("tail", "hips")), "listed twice"),
        (many_joints(), "at most 1024"),
        ("[[mesh]]\nname = \"bodyShape\"\n".into(), "\"bodyShape\" is a name the model already has"),
        (format!("{}[[mesh]]\nname = \"tail\"\n", joint("tail", "hips")), "\"tail\" is a name the model already has"),
        ("[[mesh]]\nname = \"tail\"\nparent = \"nothing\"\n".into(), "parent \"nothing\""),
    ];
    let before = model();
    for (text, mention) in cases {
        let mut after = before.clone();
        let error =
            RigPatch::parse(&text).and_then(|rig| apply_rig_patch(&mut after, &rig)).expect_err(&text).to_string();
        assert!(error.contains(mention), "{text}: {error}");
        assert_eq!(after, before, "{text}");
    }
}
