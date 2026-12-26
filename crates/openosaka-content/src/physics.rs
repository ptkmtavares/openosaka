//! The facts the modern secondary physics (hair, dress, collider world) needs about an asset: which bones carry body
//! capsules, which meshes are room volumes, which mesh is the body skin, how thick the hair strands are and how a garment
//! behaves. They are data instead of names in the physics code.
//!
//! The base game's data is an embedded document (`base`) keyed by model name; a model that carries its own `PhysicsDef`
//! replaces the entry of its name wholesale (`effective`). `PhysicsDef::parse` reads the JSON schema of the design
//! (`extras.openosaka.physics`, documented in `docs/modding/Secondary-Physics.md`) with every number range-checked and every unknown key refused.
//!
mod embedded;
mod parse;
mod skirt;
mod validate;

pub(crate) use embedded::inherited;
pub use embedded::{base, effective};

/// Strands (guide pairs, drawn segments) of the actor's hair: the length of `HAIR_TOPOLOGY` in the scene's hair solver.
pub const HAIR_STRANDS: usize = 9;
/// The root guides of the actor's hair, in the order of the scene's `HAIR_ANCHORS`: what [`HairDef::hang`] is keyed by.
pub const HAIR_ROOTS: [&str; 7] =
    ["hairMomiL", "hairMomiR", "hairBackLA", "hairBackRA", "hairBackLB", "hairBackRB", "hairBackC"];
/// Most strands a model may add to its hair ([`HairDef::strands`]).
pub const MAX_ADDED_STRANDS: usize = 16;
/// Most joints of an added strand, its root included.
pub const MAX_STRAND_JOINTS: usize = 16;
/// Most body capsules a descriptor may hold: the collider world keeps 32 shapes per garment and the dress brings its own 6
/// helper colliders (`MAX_SHAPES` and `HELPER_COUNT` of `openosaka-scene`, which pins this number to them in a test).
pub const MAX_CAPSULES: usize = 26;
/// Most room volumes one model's descriptor may hold: one bit of a point's mask each (`MAX_VOLUMES` of `openosaka-scene`).
pub const MAX_VOLUMES: usize = 64;
/// Most vertices a cloth geometry may have, well below the collider world's `u16` point-index limit.
/// Source: the largest base cloth, ETONADRESS, has 437 vertices.
pub const MAX_LOOSE_POINTS: usize = 4096;
/// Most cloth profiles one model's descriptor may hold: far more than a model has cloth materials.
pub const MAX_CLOTH_PROFILES: usize = 64;
/// Longest bone, mesh, geometry or material name (bytes) the descriptor accepts: hostile input must not allocate megabytes per name.
pub const MAX_NAME: usize = 256;

/// Which garments a body capsule is solid for (hair, dress), or which capsules a garment collides with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Meets(u8);

impl Meets {
    /// Nothing.
    pub const NONE: Self = Self(0);
    /// The hair.
    pub const HAIR: Self = Self(1);
    /// The dress (every cloth garment unless its profile says otherwise).
    pub const DRESS: Self = Self(2);

    /// Whether `self` and `other` share a tag.
    pub const fn has(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// The tags of both.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// A body capsule from the bone `from` to the bone `to`.
#[derive(Clone, Debug, PartialEq)]
pub struct CapsuleDef {
    /// Name of the bone at the first end.
    pub from: String,
    /// Name of the bone at the second end.
    pub to: String,
    /// Radius in units; `None` derives it at load from the skin of the actor: the 90th percentile of the distance of the vertices
    /// `from` carries the most to the segment, in the bind pose (a capsule whose bone carries too few vertices is skipped).
    pub radius: Option<f32>,
    /// Who collides with the capsule; `None` is the default, the dress ([`Meets::DRESS`]), and also lets a garment that is pinned
    /// inside the capsule leave it out of its colliders (a skirt hangs from the body it grows out of). A list is taken as written.
    pub meets: Option<Meets>,
    /// The garment's skin hold skips the body-mesh vertices that the two bones and every bone below them in the skeleton carry the
    /// most (an arm: hands and fingers cross a skirt).
    pub ignore_skin: bool,
}

/// How much of a mesh's bounds a volume keeps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cut {
    /// The whole bounding box.
    Whole,
    /// The upper `t` units under the top face (reaches below the box when the mesh is flatter than that).
    Top(f32),
}

/// A room volume: the box of the geometry named `geometry`, cut as `cut` says.
#[derive(Clone, Debug, PartialEq)]
pub struct VolumeDef {
    /// Name of the geometry of the mesh the volume stands for.
    pub geometry: String,
    /// How much of its bounds the volume keeps.
    pub cut: Cut,
    /// How far modern cloth may depress the top surface, in world units. Hair sees the full height.
    /// This field is available in the embedded descriptor; glTF node volumes always use zero.
    pub cloth_sink: f32,
}

/// A strand of hair made of joints of the model, simulated beside the sixteen guides by the modern hair.
#[derive(Clone, Debug, PartialEq)]
pub struct StrandDef {
    /// The joints from the root to the tip, each the child of the one before. The parent of the root carries the strand.
    pub joints: Vec<String>,
    /// Half-width of the strand: its clearance from a surface, in world units.
    pub radius: f32,
    /// See [`HairDef::hang`].
    pub hang: f32,
}

/// The modern hair's own facts. The guide indices are the original's and stay in code.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HairDef {
    /// Half-width of each drawn strand in the order of the nine guide pairs of the hair: a strand's clearance from a surface.
    /// `None` derives them from the actor's skinned hair strip when the hair is built (the largest distance of a strip vertex a
    /// strand carries to its guide segment, the back strands times a share of it, see `openosaka-scene`'s `derive_strand_radii`).
    pub strand_radii: Option<[f32; HAIR_STRANDS]>,
    /// Per root guide ([`HAIR_ROOTS`]), how much of the tilt of the head its strand does not follow at rest: 0 keeps the
    /// strand where the head carries it, 1 lets it hang the way it does under an upright head.
    pub hang: [f32; HAIR_ROOTS.len()],
    /// The strands the model adds.
    pub strands: Vec<StrandDef>,
}

/// Class of a garment: a preset that fills the other fields of its [`ClothProfile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// A skirt: today's modern dress.
    Skirt,
    /// A free garment (a ribbon): world gravity, no drape, no swing, no silhouette tether, no skin hold.
    Free,
}

/// Which force pulls a garment's loose points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gravity {
    /// The shared secondary force: the original's gravity plus the force the leg helpers write.
    Shared,
    /// The original's constant world gravity alone.
    World,
}

/// A garment as one damped oscillator in the frame of the body that carries it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swing {
    /// Natural frequency, radians per update.
    pub frequency: f32,
    /// Damping ratio.
    pub damping: f32,
    /// Share of the pinned points' motion the loose points ride in addition to the swing.
    pub carry: f32,
    /// How much more than the loose points are displaced the oscillator may hold (units).
    pub slack: f32,
    /// Largest motion of the pinned points per update that drives it (units).
    pub limit: f32,
    /// Powers of the horizontal share of the motion that drive it.
    pub sharpness: i32,
}

/// Hangs a garment from the pose: its loose points are drawn to where the hips and thighs carry them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drape {
    /// Share of the way to that place a loose point is drawn in one update.
    pub hold: f32,
    /// How far the hem leans behind the body, as a share of the swing's offset.
    pub lag: f32,
}

/// Holds the loose points within `distance` of the nearest body shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Silhouette {
    /// Farthest a loose point is allowed from the surface of the nearest body shape (units).
    pub distance: f32,
    /// Points at least this close to where the body carries them rigidly skip the search (units).
    pub rigid_near: f32,
}

/// Holds the garment outside the skinned body mesh: each patch of cloth on the outside of the skin it covers in the bind pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkinHold {
    /// How far outside the skin the cloth is held at most (units); cloth modelled closer is held closer.
    pub offset: f32,
    /// How many links from the pins the body shapes hold the garment at their full distance (see `tightness`).
    pub rows: f32,
    /// How much closer to the body than their contact distance the shapes let the points next to the pins (units).
    pub tightness: f32,
}

/// Swing thresholds below which a garment may sleep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RestSwing {
    /// Maximum offset, in units.
    pub offset: f32,
    /// Maximum speed, in units per update.
    pub speed: f32,
}

/// When a garment goes to sleep (its stages are skipped, its points kept).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sleep {
    /// Most the pinned points may move per update to count as at rest (units).
    pub motion: f32,
    /// Most the loose points may move per update on average to count as at rest (units).
    pub moved: f32,
    /// How far the pinned points may drift since it fell asleep before it wakes (units).
    pub drift: f32,
    /// Updates running at rest before it sleeps.
    pub after: u32,
    /// Offset (units) and speed (units per update) of the swing under which it counts as at rest.
    pub swing: RestSwing,
}

/// How a cloth garment behaves in the modern physics. [`ClothProfile::skirt`] is today's dress to the last digit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClothProfile {
    /// The preset this profile started from.
    pub class: Class,
    /// Clearance the cloth keeps from a surface (the thickness of the drawn cloth, units).
    pub clearance: f32,
    /// Share of the tangential speed a sliding contact removes.
    pub friction: f32,
    /// Static friction: a contact whose tangential displacement is at most this multiple of its push sticks.
    pub stick: f32,
    /// Deepest a body shape may push a point in one substep (units).
    pub max_push: f32,
    /// Link passes per stage.
    pub passes: u32,
    /// Share of a link's stiffness when it is compressed.
    pub compression: f32,
    /// Share of its speed a point keeps from one stage to the next.
    pub retain: f32,
    /// The force on the loose points.
    pub gravity: Gravity,
    /// The rest the pose gives it; `None` leaves it to gravity, its links and its contacts.
    pub drape: Option<Drape>,
    /// The oscillator of the garment as a whole; `None` leaves it to its links.
    pub swing: Option<Swing>,
    /// The tether to the body's silhouette; `None` for none.
    pub silhouette: Option<Silhouette>,
    /// The hold outside the body's skin; `None` for none.
    pub skin: Option<SkinHold>,
    /// When it sleeps.
    pub sleep: Sleep,
    /// The capsules it collides with.
    pub meets: Meets,
    /// Share of the pinned points' travel by which the body may push a dragged point deeper than `max_push`.
    pub drag: f32,
}

/// What the modern physics knows about one model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhysicsDef {
    /// Name of the mesh that is the body skin the dress is held outside of.
    pub body_mesh: Option<String>,
    /// Name of the mesh whose triangles on the `head` joint hold the hair out; `None` takes them from `body_mesh`.
    pub head_mesh: Option<String>,
    /// Body capsules.
    pub capsules: Vec<CapsuleDef>,
    /// Room volumes.
    pub volumes: Vec<VolumeDef>,
    /// Profile of each cloth material, by material name; a cloth not listed here is a skirt.
    pub cloth: Vec<(String, ClothProfile)>,
    /// The hair's facts.
    pub hair: Option<HairDef>,
}

impl PhysicsDef {
    /// The profile of the cloth material `material`: its entry, or a skirt.
    pub fn profile(&self, material: &str) -> ClothProfile {
        self.cloth.iter().find(|(name, _)| name == material).map_or_else(ClothProfile::skirt, |(_, profile)| *profile)
    }
}

/// What the `physics` of one glTF node says: the node's own capsule, that its mesh is a room volume, that its mesh
/// is the body skin. [`decode_glb_model`](crate::model::decode_glb_model) assembles the nodes' and materials' blocks into the
/// model's [`PhysicsDef`].
#[derive(Clone, Debug, PartialEq)]
pub struct NodePhysics {
    /// A body capsule from this node (the bone) to the one named `to`.
    pub capsule: Option<NodeCapsule>,
    /// The box of this node's mesh is a room volume, cut this way.
    pub volume: Option<Cut>,
    /// This node's mesh is the body skin the dress is held outside of.
    pub body: bool,
    /// This node's mesh is the head surface the hair is held outside of.
    pub head: bool,
}

/// The capsule of a node: the descriptor's [`CapsuleDef`] without its `from`, which is the node's own name.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeCapsule {
    /// Name of the bone at the second end.
    pub to: String,
    /// Radius in units; `None` derives it from the skin, see [`CapsuleDef::radius`].
    pub radius: Option<f32>,
    /// See [`CapsuleDef::meets`].
    pub meets: Option<Meets>,
    /// See [`CapsuleDef::ignore_skin`].
    pub ignore_skin: bool,
}

#[cfg(test)]
mod tests {
    //! The base descriptor, parser refusals, override rule, node blocks and validation messages.
    use super::parse::{MAX_TAGS, parse_profile};
    use super::*;
    use crate::{ModelAsset, Result, TransformNode};
    use serde_json::{Map, Value};

    fn capsule(from: &str, to: &str, radius: Option<f32>, hair: bool, dress: bool, arm: bool) -> CapsuleDef {
        let meets = Some(match (hair, dress) {
            (true, true) => Meets::HAIR.union(Meets::DRESS),
            (true, false) => Meets::HAIR,
            (false, true) => Meets::DRESS,
            (false, false) => Meets::NONE,
        });
        CapsuleDef { from: from.into(), to: to.into(), radius, meets, ignore_skin: arm }
    }

    fn volume(geometry: &str, cut: Cut) -> VolumeDef {
        VolumeDef { geometry: geometry.into(), cut, cloth_sink: 0.0 }
    }

    fn model(name: &str, physics: Option<PhysicsDef>) -> ModelAsset {
        ModelAsset {
            name: name.into(),
            nodes: Vec::new(),
            transforms: Vec::new(),
            materials: Vec::new(),
            geometries: Vec::new(),
            meshes: Vec::new(),
            roots: Vec::new(),
            textures: Vec::new(),
            physics,
            lights: Vec::new(),
        }
    }

    #[test]
    fn embedded_descriptor_parses() {
        let osaka = base("OSAKA").expect("the base describes OSAKA");
        assert_eq!(osaka.body_mesh.as_deref(), Some("osaka2003EShape"));
        assert!(!osaka.capsules.is_empty());
        assert!(osaka.capsules.iter().all(|capsule| !capsule.from.is_empty() && !capsule.to.is_empty()));
        for name in ["ROOM", "KOTATSU", "CHAIR"] {
            let descriptor = base(name).expect("room model has a descriptor");
            assert!(descriptor.volumes.iter().all(|volume| !volume.geometry.is_empty()));
            assert!(!descriptor.volumes.is_empty());
        }
        let skirt = ClothProfile::skirt();
        let parsed = parse_profile(&serde_json::json!({"class": "skirt"}), "test").expect("skirt");
        assert_eq!(parsed, skirt);
        let free = parse_profile(&serde_json::json!({"class": "free"}), "test").expect("free");
        assert_eq!((free.gravity, free.swing, free.silhouette, free.skin), (Gravity::World, None, None, None));
        assert_eq!(free.drape, None);
        assert_eq!(free, ClothProfile::free());
    }

    #[test]
    fn parse_refuses_unknown_keys_and_out_of_range_values() {
        let cloth = |profile: Value| PhysicsDef::parse(&serde_json::json!({"cloth": {"M": profile}}), "test");
        let refused = |result: Result<PhysicsDef>, key: &str| {
            let message = result.expect_err("refused").to_string();
            assert!(message.contains(key), "the error names `{key}`: {message}");
        };
        refused(cloth(serde_json::json!({"clearance": 5})), "clearance");
        refused(cloth(serde_json::json!({"bogus": 1})), "bogus");
        refused(cloth(serde_json::json!({"clearance": null})), "clearance");
        refused(cloth(serde_json::json!({"friction": "nan"})), "friction");
        refused(cloth(serde_json::json!({"class": "x"})), "class");
        refused(cloth(serde_json::json!({"passes": 1.5})), "passes");
        refused(cloth(serde_json::json!({"swing": {"wobble": 1}})), "wobble");
        refused(cloth(serde_json::json!({"skin": {"rows": 0}})), "rows");
        refused(cloth(serde_json::json!({"drape": {"hold": 1.5}})), "hold");
        refused(PhysicsDef::parse(&serde_json::json!({"capsules": [{"from": "a"}]}), "test"), "to");
        refused(
            PhysicsDef::parse(&serde_json::json!({"capsules": [{"from": "a", "to": "b", "meets": ["x"]}]}), "t"),
            "meets",
        );
        refused(PhysicsDef::parse(&serde_json::json!({"volumes": [{"geometry": "g", "cut": "half"}]}), "t"), "cut");
        refused(PhysicsDef::parse(&serde_json::json!({"hair": {"strand_radii": [1.0]}}), "t"), "strand_radii");
        refused(PhysicsDef::parse(&serde_json::json!({"physics": {}}), "t"), "physics");
        // The edges of a range are inside it, and a Blender-shaped 1/0 boolean is a boolean.
        let edge =
            cloth(serde_json::json!({"clearance": 2, "max_push": 0.1, "passes": 4, "swing": null})).expect("edges");
        assert_eq!(edge.cloth[0].1.swing, None);
        let capsule =
            PhysicsDef::parse(&serde_json::json!({"capsules": [{"from": "a", "to": "b", "ignore_skin": 1}]}), "t")
                .expect("capsule");
        assert_eq!(capsule.capsules[0].meets, None, "the default: the dress, and the pins' derivation");
        assert!(capsule.capsules[0].ignore_skin && capsule.capsules[0].radius.is_none());
    }

    #[test]
    fn parse_bounds_what_a_hostile_descriptor_may_hold() {
        let capsule = serde_json::json!({"from": "a", "to": "b"});
        let refused = |value: Value, key: &str| {
            let message = PhysicsDef::parse(&value, "t").expect_err("refused").to_string();
            assert!(message.contains(key), "the error names `{key}`: {message}");
        };
        let full = serde_json::json!({"capsules": vec![capsule.clone(); MAX_CAPSULES]});
        assert_eq!(PhysicsDef::parse(&full, "t").expect("at the cap").capsules.len(), MAX_CAPSULES);
        refused(serde_json::json!({"capsules": vec![capsule; MAX_CAPSULES + 1]}), "capsules");
        refused(serde_json::json!({"volumes": vec![serde_json::json!({"geometry": "g"}); MAX_VOLUMES + 1]}), "volumes");
        let profiles: Map<String, Value> =
            (0..=MAX_CLOTH_PROFILES).map(|n| (n.to_string(), serde_json::json!({}))).collect();
        refused(serde_json::json!({ "cloth": profiles }), "cloth");
        refused(serde_json::json!({"body_mesh": "x".repeat(MAX_NAME + 1)}), "body_mesh");
        refused(
            serde_json::json!({"capsules": [{"from": "a", "to": "b", "meets": vec!["hair"; MAX_TAGS + 1]}]}),
            "meets",
        );
        refused(serde_json::json!({"hair": {"strand_radii": vec![1.0; 3]}}), "strand_radii");
        let nine = PhysicsDef::parse(&serde_json::json!({"hair": {"strand_radii": vec![1.0; HAIR_STRANDS]}}), "t");
        let nine = nine.expect("nine radii").hair.expect("a hair block");
        assert_eq!(nine, HairDef { strand_radii: Some([1.0; HAIR_STRANDS]), ..HairDef::default() });
    }

    #[test]
    fn hair_says_which_strands_hang_and_which_the_model_adds() {
        let parse = |hair: Value| PhysicsDef::parse(&serde_json::json!({ "hair": hair }), "t");
        let strand = |joints: &[&str]| serde_json::json!({"joints": joints, "radius": 2});
        let hair = parse(serde_json::json!({
            "hang": {"hairMomiR": 1, "hairBackC": 0.5},
            "strands": [{"joints": ["a", "b", "c"], "radius": 2, "hang": 0.25}, strand(&["d", "e"])],
        }))
        .expect("valid hair")
        .hair
        .expect("a hair block");
        assert_eq!(hair.hang, [0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.5]);
        assert_eq!((hair.strands[0].joints.len(), hair.strands[0].radius, hair.strands[0].hang), (3, 2.0, 0.25));
        assert_eq!(hair.strands[1].hang, 1.0, "an added strand hangs unless it says otherwise");
        for (refused, key) in [
            (serde_json::json!({"hang": {"hairMomiLm": 1}}), "hairMomiLm"),
            (serde_json::json!({"hang": {"hairMomiL": 1.5}}), "hairMomiL"),
            (serde_json::json!({"strands": [strand(&["a"])]}), "joints"),
            (serde_json::json!({"strands": [strand(&["a", "b", "a"])]}), "`a`"),
            (serde_json::json!({"strands": [strand(&["a", "b"]), strand(&["b", "c"])]}), "`b`"),
            (serde_json::json!({"strands": [{"joints": ["a", "b"]}]}), "radius"),
            (serde_json::json!({"strands": vec![strand(&["a", "b"]); MAX_ADDED_STRANDS + 1]}), "strands"),
        ] {
            let message = parse(refused.clone()).expect_err("refused").to_string();
            assert!(message.contains(key), "{refused} names {key}: {message}");
        }
    }

    #[test]
    fn a_patch_replaces_only_the_blocks_it_names() {
        let base = PhysicsDef {
            body_mesh: Some("skin".into()),
            capsules: vec![capsule("a", "b", None, true, true, false)],
            ..PhysicsDef::default()
        };
        let patched = base.clone().patched(&serde_json::json!({"head_mesh": "hull"}), "t").expect("valid");
        assert_eq!(patched, PhysicsDef { head_mesh: Some("hull".into()), ..base.clone() });
        let bare = base.clone().patched(&serde_json::json!({"capsules": []}), "t").expect("valid");
        assert!(bare.capsules.is_empty() && bare.body_mesh == base.body_mesh);
        let refused = base.patched(&serde_json::json!({"volumes": []}), "t").expect_err("a room's block");
        assert!(refused.to_string().contains("volumes"), "{refused}");
    }

    #[test]
    fn an_added_strand_must_be_a_chain_of_joints_of_the_model() {
        let node = |name: &str, parent: Option<usize>, transform: usize| crate::SceneNode {
            name: name.into(),
            attribute: 4,
            parent,
            children: Vec::new(),
            reference: crate::NodeReference::Transform(transform),
        };
        let mut asset = model("OSAKA", None);
        asset.nodes = vec![
            node("head", Some(9), 0),
            node("tail1", Some(0), 1),
            node("tail2", Some(1), 2),
            node("bow", Some(2), 3),
            node("tip1", Some(3), 4),
            node("tip2", Some(4), 5),
            node("hairMomiL", Some(0), 6),
            node("bead1", Some(6), 7),
            node("bead2", Some(7), 8),
            node("body", None, 9),
            node("knot1", Some(0), 10),
            node("knot2", Some(10), 11),
        ];
        let rests = |y: f32| [0.0, y, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        asset.transforms = asset
            .nodes
            .iter()
            .map(|node| crate::TransformNode {
                name: node.name.clone(),
                attribute: 1,
                scalars: rests(if node.name == "knot2" { 0.0 } else { -1.0 }),
                bind_tail: None,
            })
            .collect();
        let check = |strands: &[[&str; 2]]| {
            let strand =
                |joints: &[&str; 2]| StrandDef { joints: joints.map(String::from).into(), radius: 1.0, hang: 1.0 };
            let hair = HairDef { strands: strands.iter().map(strand).collect(), ..HairDef::default() };
            PhysicsDef { hair: Some(hair), ..PhysicsDef::default() }.validate(&asset)
        };
        assert!(check(&[["tail1", "tail2"]]).is_ok());
        assert!(check(&[["tip1", "tip2"]]).is_ok(), "nothing above it swings");
        for (strands, named) in [
            (&[["tail1", "tail3"]][..], "`tail3` is not a node"),
            (&[["tail2", "tail1"]], "`tail1` is not a child"),
            (&[["body", "head"]], "`body` has no parent"),
            (&[["head", "tail1"]], "`head` holds `hairMomiL`"),
            (&[["knot1", "knot2"]], "`knot2` rests where `knot1` does"),
            (&[["hairMomiL", "bead1"]], "`hairMomiL` is a guide"),
            (&[["bead1", "bead2"]], "`bead1` hangs from `hairMomiL`"),
            (&[["tail1", "tail2"], ["tip1", "tip2"]], "`tip1` hangs from `tail2`"),
        ] {
            let message = check(strands).expect_err(named).to_string();
            assert!(message.contains(named), "{strands:?}: {message}");
        }
    }

    #[test]
    fn a_patch_over_an_actor_that_lacks_parts_of_the_base_entry_keeps_what_resolves() {
        let named = &base("OSAKA").expect("OSAKA").capsules[0];
        let node = |name: &str| crate::SceneNode {
            name: name.into(),
            attribute: 4,
            parent: None,
            children: Vec::new(),
            reference: crate::NodeReference::Transform(0),
        };
        let mut asset = model("OSAKA", None);
        asset.nodes = vec![node(&named.from), node(&named.to)];
        let patch = serde_json::json!({ "hair": { "hang": { "hairMomiL": 1.0 } } });
        let patched = inherited(&asset).patched(&patch, "t").expect("a hair table");
        assert_eq!((patched.capsules.as_slice(), &patched.body_mesh), (std::slice::from_ref(named), &None));
        assert!(patched.validate(&asset).is_ok(), "only what the model has is left");
    }

    #[test]
    fn a_model_with_its_own_physics_replaces_the_embedded_entry() {
        let own = PhysicsDef { volumes: vec![volume("mine", Cut::Whole)], ..PhysicsDef::default() };
        assert_eq!(effective(&model("ROOM", Some(own.clone()))).volumes, own.volumes, "its own, not the base ROOM's");
        assert_eq!(effective(&model("ROOM", None)), base("ROOM").expect("ROOM"), "no data: the base's");
        assert_eq!(
            effective(&model("ROOM", Some(PhysicsDef::default()))),
            &PhysicsDef::default(),
            "an explicit empty descriptor is an override: the room loses its volumes"
        );
        assert_eq!(effective(&model("SOMETHINGELSE", None)), &PhysicsDef::default(), "no base entry: nothing");
    }

    #[test]
    fn a_mod_actor_without_hair_data_has_no_radii_and_derives_them() {
        let capsules_only = PhysicsDef { body_mesh: Some("mine".into()), ..PhysicsDef::default() };
        assert_eq!(effective(&model("OSAKA", Some(capsules_only))).hair, None, "its descriptor replaces the base's");
        let own = HairDef { strand_radii: Some([1.0; HAIR_STRANDS]), ..HairDef::default() };
        let with_hair = PhysicsDef { hair: Some(own.clone()), ..PhysicsDef::default() };
        assert_eq!(effective(&model("OSAKA", Some(with_hair))).hair, Some(own), "its own wins when it has one");
        let parsed = PhysicsDef::parse(&serde_json::json!({"hair": {}}), "t").expect("an empty hair block");
        assert_eq!(parsed.hair, Some(HairDef::default()), "no radii: derive");
    }

    #[test]
    fn a_node_block_reads_both_volume_spellings_and_integer_booleans() {
        let parse = |text: &str| NodePhysics::parse(&serde_json::from_str(text).expect("json"), "node `Seat`");
        let spelled = |text: &str| parse(text).expect(text).volume;
        assert_eq!(spelled(r#"{"volume": "whole"}"#), Some(Cut::Whole));
        assert_eq!(spelled(r#"{"volume": {"top": 6}}"#), Some(Cut::Top(6.0)));
        assert_eq!(spelled(r#"{"volume": {"cut": {"top": 6}}}"#), Some(Cut::Top(6.0)));
        assert_eq!(spelled(r#"{"volume": {"cut": "whole"}}"#), Some(Cut::Whole));
        let block = parse(r#"{"body": 1, "capsule": {"to": "b", "radius": 2, "ignore_skin": 1, "meets": ["hair"]}}"#)
            .expect("integer booleans");
        let capsule = block.capsule.expect("capsule");
        assert!(block.body && capsule.ignore_skin);
        assert_eq!((capsule.to.as_str(), capsule.radius, capsule.meets), ("b", Some(2.0), Some(Meets::HAIR)));
        assert!(!parse(r#"{"body": 0}"#).expect("zero").body);
        for hostile in [
            r#"{"body": 2}"#,
            r#"{"body": "yes"}"#,
            r#"{"volume": {"top": -1}}"#,
            r#"{"volume": {"top": 1e30}}"#,
            r#"{"capsule": {"to": "b", "radius": 0}}"#,
            r#"{"capsule": {"radius": 1}}"#,
            r#"{"capsule": {"to": "b", "extra": 1}}"#,
            r#"{"unknown": 1}"#,
            r#"[]"#,
        ] {
            let message = parse(hostile).expect_err(hostile).to_string();
            assert!(message.contains("node `Seat`"), "{hostile}: {message}");
        }
    }

    #[test]
    fn validation_names_what_the_model_lacks() {
        let mut asset = model("PROP", None);
        for name in ["Hip", "Knee"] {
            asset.transforms.push(TransformNode {
                name: name.into(),
                attribute: 1,
                scalars: [0.0; 9],
                bind_tail: None,
            });
        }
        let physics = |capsule: CapsuleDef| PhysicsDef { capsules: vec![capsule], ..PhysicsDef::default() };
        assert!(physics(capsule("Hip", "Knee", Some(2.0), false, true, false)).validate(&asset).is_ok());
        let missing =
            physics(capsule("Hip", "Ankle", Some(2.0), false, true, false)).validate(&asset).expect_err("no Ankle");
        assert!(missing.to_string().contains("PROP") && missing.to_string().contains("Ankle"), "{missing}");
        let volume = PhysicsDef { volumes: vec![volume("nothing_000", Cut::Whole)], ..PhysicsDef::default() };
        assert!(volume.validate(&asset).expect_err("no geometry").to_string().contains("nothing_000"));
        let body = PhysicsDef { body_mesh: Some("Skin".into()), ..PhysicsDef::default() };
        assert!(body.validate(&asset).expect_err("no mesh").to_string().contains("Skin"));
        let many = PhysicsDef {
            capsules: vec![capsule("Hip", "Knee", Some(2.0), false, true, false); MAX_CAPSULES + 1],
            ..PhysicsDef::default()
        };
        let message = many.validate(&asset).expect_err("too many").to_string();
        assert!(message.contains("capsules") && message.contains("at most"), "{message}");
    }
}
