//! The facts the modern secondary physics (hair, dress, collider world) needs about an asset: which bones carry body
//! capsules, which meshes are room volumes, which mesh is the body skin, how thick the hair strands are and how a garment
//! behaves. They are data instead of names in the physics code.
//!
//! The base game's data is an embedded document (`base`) keyed by model name; a model that carries its own `PhysicsDef`
//! replaces the entry of its name wholesale (`effective`). `PhysicsDef::parse` reads the JSON schema of the design
//! (`extras.openosaka.physics`, documented in `docs/modding/Secondary-Physics.md`) with every number range-checked and every unknown key refused.
//!
//! Lengths are in world units, the units the constants below were measured in.
mod embedded;
mod parse;
mod skirt;
#[cfg(test)]
mod tests;
mod validate;

pub use embedded::{base, effective};

/// Strands (guide pairs, drawn segments) of the actor's hair: the length of `HAIR_TOPOLOGY` in the scene's hair solver.
pub const HAIR_STRANDS: usize = 9;
/// Most body capsules a descriptor may hold: the collider world keeps 32 shapes per garment and the dress brings its own 6
/// helper colliders (`MAX_SHAPES` and `HELPER_COUNT` of `openosaka-scene`, which pins this number to them in a test).
pub const MAX_CAPSULES: usize = 26;
/// Most room volumes one model's descriptor may hold: one bit of a point's mask each (`MAX_VOLUMES` of `openosaka-scene`).
pub const MAX_VOLUMES: usize = 64;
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
}

/// The modern hair's own facts. The guide indices are the original's and stay in code.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HairDef {
    /// Half-width of each drawn strand in the order of the nine guide pairs of the hair: a strand's clearance from a surface.
    /// `None` derives them from the actor's skinned hair strip when the hair is built (the largest distance of a strip vertex a
    /// strand carries to its guide segment, the back strands times a share of it, see `openosaka-scene`'s `derive_strand_radii`).
    pub strand_radii: Option<[f32; HAIR_STRANDS]>,
}

/// Class of a garment: a preset that fills the other fields of its [`ClothProfile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// A skirt: today's modern dress.
    Skirt,
    /// A free garment (a ribbon): world gravity, no swing, no silhouette tether, no skin hold.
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

/// Holds the loose points within `distance` of the nearest body shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Silhouette {
    /// Farthest a loose point is allowed from the surface of the nearest body shape (units).
    pub distance: f32,
    /// Points at least this close to where the body carries them rigidly skip the search (units).
    pub rigid_near: f32,
}

/// Holds the garment outside the skinned body mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkinHold {
    /// How far outside the skin a point is held, on top of its clearance (units).
    pub offset: f32,
    /// How many links from the pins the garment takes to be pushed out of the skin in full.
    pub rows: f32,
    /// How much closer to the body than their contact distance the shapes let the points next to the pins (units).
    pub tightness: f32,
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
    pub swing: [f32; 2],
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

/// What the `physics` of one glTF node says (spec 8.2): the node's own capsule, that its mesh is a room volume, that its mesh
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

/// Most vertices a cloth geometry may have: every one may be a loose point of the dress. About nine times the largest base
/// garment (437 vertices, `ETONADRESS`, measured on the imported content) and far under the 65 535 the collider world's `u16`
/// point indices address.
pub const MAX_LOOSE_POINTS: usize = 4096;
